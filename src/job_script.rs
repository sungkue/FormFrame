//! Job scripts: a small Python-like language whose last expression statement is the request.
//! Evaluation gives the same `J` tree a JSON job gives, plus the script line of every object and
//! array in it; nothing after `read_job` sees the difference except the error decorator.
use crate::J;
use std::{collections::BTreeMap, rc::Rc};

const MAX_STEPS: u64 = 20_000_000;
const MAX_NEST: usize = 100;
const MAX_CALLS: usize = 200;
const REQUEST_CAP: usize = 4 << 20;
const DOC: &str = "docs/ai/script.md";
const WIDTH: usize = 100;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sym {
    LParen,
    RParen,
    LBrack,
    RBrack,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Dot,
    Assign,
    AddEq,
    SubEq,
    MulEq,
    DivEq,
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}
// two-character symbols first, so `**` is not read as two `*`
const SYMS: [(&str, Sym); 27] = [
    ("**", Sym::Pow),
    ("//", Sym::FloorDiv),
    ("==", Sym::Eq),
    ("!=", Sym::Ne),
    ("<=", Sym::Le),
    (">=", Sym::Ge),
    ("+=", Sym::AddEq),
    ("-=", Sym::SubEq),
    ("*=", Sym::MulEq),
    ("/=", Sym::DivEq),
    ("(", Sym::LParen),
    (")", Sym::RParen),
    ("[", Sym::LBrack),
    ("]", Sym::RBrack),
    ("{", Sym::LBrace),
    ("}", Sym::RBrace),
    (",", Sym::Comma),
    (":", Sym::Colon),
    (".", Sym::Dot),
    ("=", Sym::Assign),
    ("+", Sym::Add),
    ("-", Sym::Sub),
    ("*", Sym::Mul),
    ("/", Sym::Div),
    ("%", Sym::Mod),
    ("<", Sym::Lt),
    (">", Sym::Gt),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kw {
    Def,
    For,
    In,
    If,
    Elif,
    Else,
    Return,
    Pass,
    And,
    Or,
    Not,
    True,
    False,
    None,
}
const KWS: [(&str, Kw); 17] = [
    ("def", Kw::Def),
    ("for", Kw::For),
    ("in", Kw::In),
    ("if", Kw::If),
    ("elif", Kw::Elif),
    ("else", Kw::Else),
    ("return", Kw::Return),
    ("pass", Kw::Pass),
    ("and", Kw::And),
    ("or", Kw::Or),
    ("not", Kw::Not),
    ("True", Kw::True),
    ("False", Kw::False),
    ("None", Kw::None),
    // the JSON spellings, so a pasted JSON value is also a script value
    ("true", Kw::True),
    ("false", Kw::False),
    ("null", Kw::None),
];
const UNSUPPORTED: [&str; 20] = [
    "import", "from", "class", "while", "lambda", "try", "except", "finally", "with", "raise",
    "del", "global", "nonlocal", "break", "continue", "yield", "assert", "async", "await", "is",
];

#[derive(Clone, PartialEq, Debug)]
enum FPart {
    Lit(String),
    /// expression text and its `.Nf` precision
    Code(String, Option<usize>),
}

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Name(String),
    Kw(Kw),
    Unsupported(&'static str),
    Num(f64),
    Str(String),
    FStr(Vec<FPart>),
    Sym(Sym),
    Newline,
    Indent,
    Dedent,
    End,
}

struct Fail {
    line: usize,
    what: String,
}
type Res<T> = Result<T, Fail>;
fn fail_at<T>(line: usize, what: impl Into<String>) -> Res<T> {
    Err(Fail {
        line,
        what: what.into(),
    })
}
fn unsupported(word: &str) -> String {
    format!("`{word}` is not supported; the supported constructs are listed in {DOC}")
}

fn word(s: &str) -> Tok {
    if let Some((_, k)) = KWS.iter().find(|(w, _)| *w == s) {
        Tok::Kw(*k)
    } else if let Some(w) = UNSUPPORTED.iter().find(|w| **w == s) {
        Tok::Unsupported(w)
    } else {
        Tok::Name(s.to_owned())
    }
}

/// Reads the escape after a backslash; an unknown escape keeps its backslash, as Python does.
fn escape(chars: &[char], i: &mut usize, out: &mut String) -> Result<(), String> {
    let c = *chars.get(*i).ok_or("unfinished string escape")?;
    *i += 1;
    match c {
        'n' => out.push('\n'),
        't' => out.push('\t'),
        'r' => out.push('\r'),
        '\\' | '\'' | '"' => out.push(c),
        'u' => {
            let hex: String = chars
                .get(*i..*i + 4)
                .ok_or("bad \\u escape")?
                .iter()
                .collect();
            *i += 4;
            let n = u32::from_str_radix(&hex, 16).map_err(|_| "bad \\u escape")?;
            out.push(char::from_u32(n).ok_or("bad \\u escape")?);
        }
        c => {
            out.push('\\');
            out.push(c);
        }
    }
    Ok(())
}

/// The parts of an f-string body: `{{`/`}}` are braces, `{expr}` and `{expr:.Nf}` are values.
fn fstring(body: &str) -> Result<Vec<FPart>, String> {
    let chars: Vec<char> = body.chars().collect();
    let (mut parts, mut lit, mut i) = (vec![], String::new(), 0);
    while i < chars.len() {
        match (chars[i], chars.get(i + 1)) {
            ('{', Some('{')) | ('}', Some('}')) => {
                lit.push(chars[i]);
                i += 2;
            }
            ('}', _) => return Err("single '}' in f-string (write '}}')".into()),
            ('{', _) => {
                let (mut depth, mut quote, start) = (0usize, None, i + 1);
                let mut colon = None;
                i += 1;
                loop {
                    let c = *chars.get(i).ok_or("unclosed '{' in f-string")?;
                    match (quote, c) {
                        (Some(q), c) if c == q => quote = None,
                        (Some(_), _) => {}
                        (None, '"' | '\'') => quote = Some(c),
                        (None, '(' | '[' | '{') => depth += 1,
                        (None, ')' | ']') => depth = depth.saturating_sub(1),
                        (None, '}') if depth == 0 => break,
                        (None, '}') => depth -= 1,
                        (None, ':') if depth == 0 && colon.is_none() => colon = Some(i),
                        _ => {}
                    }
                    i += 1;
                }
                let code: String = chars[start..colon.unwrap_or(i)].iter().collect();
                let precision = match colon {
                    None => None,
                    Some(c) => {
                        let spec: String = chars[c + 1..i].iter().collect();
                        let digits = spec
                            .strip_prefix('.')
                            .and_then(|s| s.strip_suffix('f'))
                            .and_then(|d| d.parse::<usize>().ok())
                            .ok_or(format!(
                                "f-string format ':{spec}' is not supported (only ':.Nf')"
                            ))?;
                        Some(digits)
                    }
                };
                parts.push(FPart::Lit(std::mem::take(&mut lit)));
                parts.push(FPart::Code(code, precision));
                i += 1;
            }
            ('\\', _) => {
                i += 1;
                escape(&chars, &mut i, &mut lit)?;
            }
            (c, _) => {
                lit.push(c);
                i += 1;
            }
        }
    }
    parts.push(FPart::Lit(lit));
    Ok(parts)
}

fn lex(source: &str, first_line: usize) -> Res<Vec<(Tok, usize)>> {
    let chars: Vec<char> = source.chars().collect();
    let mut out: Vec<(Tok, usize)> = Vec::new();
    let (mut i, mut line) = (0usize, first_line);
    // the line of each open bracket, for an unclosed one
    let mut open: Vec<usize> = vec![];
    let mut indents = vec![0usize];
    let mut at_line_start = true;
    while i < chars.len() {
        if at_line_start && open.is_empty() {
            let mut col = 0usize;
            while i < chars.len() {
                match chars[i] {
                    ' ' => col += 1,
                    '\t' => col += 4,
                    '\r' => {}
                    _ => break,
                }
                i += 1;
            }
            if i >= chars.len() {
                break;
            }
            if chars[i] == '#' {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if chars[i] == '\n' {
                line += 1;
                i += 1;
                continue;
            }
            let cur = *indents.last().unwrap();
            if col > cur {
                indents.push(col);
                out.push((Tok::Indent, line));
            } else if col < cur {
                while col < *indents.last().unwrap() {
                    indents.pop();
                    out.push((Tok::Dedent, line));
                }
                if col != *indents.last().unwrap() {
                    return fail_at(line, "inconsistent indentation");
                }
            }
            at_line_start = false;
        }
        let c = chars[i];
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '\n' {
            if open.is_empty() {
                if !matches!(
                    out.last().map(|t| &t.0),
                    None | Some(Tok::Newline | Tok::Indent)
                ) {
                    out.push((Tok::Newline, line));
                }
                at_line_start = true;
            }
            line += 1;
            i += 1;
        } else if c == ';' && open.is_empty() {
            out.push((Tok::Newline, line));
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '\''
            || c == '"'
            || (matches!(c, 'f' | 'F') && matches!(chars.get(i + 1), Some('\'' | '"')))
        {
            let is_f = !matches!(c, '\'' | '"');
            if is_f {
                i += 1;
            }
            let quote = chars[i];
            i += 1;
            let (mut s, mut raw) = (String::new(), String::new());
            loop {
                match chars.get(i) {
                    None | Some('\n') => return fail_at(line, "unterminated string"),
                    Some(q) if *q == quote => break,
                    Some('\\') if !is_f => {
                        i += 1;
                        escape(&chars, &mut i, &mut s).or_else(|e| fail_at(line, e))?;
                    }
                    Some('\\') => {
                        raw.push('\\');
                        raw.extend(chars.get(i + 1));
                        i += 2;
                    }
                    Some(ch) => {
                        s.push(*ch);
                        raw.push(*ch);
                        i += 1;
                    }
                }
            }
            i += 1;
            let tok = if is_f {
                Tok::FStr(fstring(&raw).or_else(|e| fail_at(line, e))?)
            } else {
                Tok::Str(s)
            };
            out.push((tok, line));
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                i += 1;
                if i < chars.len() && matches!(chars[i], '+' | '-') {
                    i += 1;
                }
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            match text.parse::<f64>() {
                Ok(n) if n.is_finite() => out.push((Tok::Num(n), line)),
                _ => return fail_at(line, format!("invalid number {text}")),
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push((word(&chars[start..i].iter().collect::<String>()), line));
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let Some((text, sym)) = SYMS.iter().find(|(t, _)| rest.starts_with(t)) else {
                return fail_at(line, format!("unexpected character '{c}'"));
            };
            i += text.len();
            match sym {
                Sym::LParen | Sym::LBrack | Sym::LBrace => {
                    open.push(line);
                    if open.len() > MAX_NEST {
                        return fail_at(line, format!("brackets nested deeper than {MAX_NEST}"));
                    }
                }
                Sym::RParen | Sym::RBrack | Sym::RBrace => {
                    if open.pop().is_none() {
                        return fail_at(line, format!("unexpected closing '{text}'"));
                    }
                }
                _ => {}
            }
            out.push((Tok::Sym(*sym), line));
        }
    }
    if let Some(at) = open.pop() {
        return fail_at(at, "unclosed bracket");
    }
    if !matches!(out.last().map(|t| &t.0), None | Some(Tok::Newline)) {
        out.push((Tok::Newline, line));
    }
    while indents.len() > 1 {
        indents.pop();
        out.push((Tok::Dedent, line));
    }
    out.push((Tok::End, line));
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}
impl BinOp {
    /// Python's precedence; a higher number binds tighter.
    fn prec(self) -> u8 {
        match self {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 4,
            BinOp::Add | BinOp::Sub => 5,
            BinOp::Mul | BinOp::Div | BinOp::FloorDiv | BinOp::Mod => 6,
            BinOp::Pow => 8,
        }
    }
}
#[derive(Clone, Copy)]
enum UnOp {
    Neg,
    Pos,
    Not,
}

enum FPiece {
    Lit(String),
    Val(Expr, Option<usize>),
}

struct Expr {
    line: usize,
    kind: X,
}
enum X {
    Lit(Value),
    FStr(Vec<FPiece>),
    Var(String),
    List(Vec<Expr>),
    Comp {
        item: Box<Expr>,
        vars: Vec<String>,
        iter: Box<Expr>,
        cond: Option<Box<Expr>>,
    },
    Dict(Vec<(Expr, Expr)>),
    Unary(UnOp, Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>, Vec<(String, Expr)>),
    Index(Box<Expr>, Box<Expr>),
}

struct UserFn {
    params: Vec<(String, Option<Expr>)>,
    body: Vec<Stmt>,
}
struct Stmt {
    line: usize,
    kind: S,
}
enum S {
    Assign(Vec<String>, Expr),
    AugAssign(String, BinOp, Expr),
    Def(String, Rc<UserFn>),
    For(Vec<String>, Expr, Vec<Stmt>),
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    Return(Option<Expr>),
    Expr(Expr),
    Pass,
}

struct AstParser {
    tokens: Vec<(Tok, usize)>,
    pos: usize,
    depth: usize,
    in_def: usize,
}
impl AstParser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].0
    }
    fn peek2(&self) -> Option<&Tok> {
        self.tokens.get(self.pos + 1).map(|t| &t.0)
    }
    fn line(&self) -> usize {
        self.tokens[self.pos].1
    }
    fn take(&mut self) -> Tok {
        let t = self.peek().clone();
        self.pos += 1;
        t
    }
    /// A parse error at the current token; an unsupported word there is named instead.
    fn err<T>(&self, what: &str) -> Res<T> {
        match self.peek() {
            Tok::Unsupported(w) => fail_at(self.line(), unsupported(w)),
            Tok::Kw(Kw::In) => fail_at(self.line(), unsupported("in")),
            Tok::Sym(Sym::Dot) => fail_at(
                self.line(),
                format!(
                    "attribute access and method calls (`xs.append(v)`) are not supported: write `xs += [v]` or a list comprehension; see {DOC}"
                ),
            ),
            t => fail_at(self.line(), format!("{what}, got {}", describe(t))),
        }
    }
    fn kw(&mut self, k: Kw) -> bool {
        let hit = self.peek() == &Tok::Kw(k);
        self.pos += hit as usize;
        hit
    }
    fn sym(&mut self, s: Sym) -> bool {
        let hit = self.peek() == &Tok::Sym(s);
        self.pos += hit as usize;
        hit
    }
    fn expect(&mut self, s: Sym) -> Res<()> {
        if self.sym(s) {
            Ok(())
        } else {
            self.err(&format!(
                "expected '{}'",
                SYMS.iter().find(|x| x.1 == s).unwrap().0
            ))
        }
    }
    fn name(&mut self) -> Res<String> {
        match self.peek().clone() {
            Tok::Name(n) => {
                self.pos += 1;
                Ok(n)
            }
            _ => self.err("expected a name"),
        }
    }
    fn skip_newlines(&mut self) {
        while self.peek() == &Tok::Newline {
            self.pos += 1;
        }
    }
    fn program(&mut self) -> Res<Vec<Stmt>> {
        let mut stmts = Vec::new();
        self.skip_newlines();
        while self.peek() != &Tok::End {
            stmts.push(self.stmt()?);
            self.skip_newlines();
        }
        Ok(stmts)
    }
    fn suite(&mut self) -> Res<Vec<Stmt>> {
        if self.peek() != &Tok::Newline {
            let st = self.simple_stmt()?;
            self.end_of_stmt()?;
            return Ok(vec![st]);
        }
        self.skip_newlines();
        if self.take() != Tok::Indent {
            self.pos -= 1;
            return self.err("expected an indented block");
        }
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek(), Tok::Dedent | Tok::End) {
            stmts.push(self.stmt()?);
            self.skip_newlines();
        }
        if self.peek() == &Tok::Dedent {
            self.pos += 1;
        }
        Ok(stmts)
    }
    fn targets(&mut self) -> Res<Vec<String>> {
        let paren = self.sym(Sym::LParen);
        let mut names = vec![self.name()?];
        while self.sym(Sym::Comma) {
            if paren && self.peek() == &Tok::Sym(Sym::RParen) {
                break;
            }
            names.push(self.name()?);
        }
        if paren {
            self.expect(Sym::RParen)?;
        }
        Ok(names)
    }
    fn end_of_stmt(&mut self) -> Res<()> {
        match self.peek() {
            Tok::Newline => {
                self.pos += 1;
                Ok(())
            }
            Tok::Dedent | Tok::End => Ok(()),
            _ => self.err("expected end of statement"),
        }
    }
    fn stmt(&mut self) -> Res<Stmt> {
        let line = self.line();
        let kind = if self.kw(Kw::Def) {
            let name = self.name()?;
            self.expect(Sym::LParen)?;
            let mut params = Vec::new();
            while !self.sym(Sym::RParen) {
                let p = self.name()?;
                let default = if self.sym(Sym::Assign) {
                    Some(self.expr()?)
                } else {
                    None
                };
                params.push((p, default));
                if !self.sym(Sym::Comma) {
                    self.expect(Sym::RParen)?;
                    break;
                }
            }
            self.expect(Sym::Colon)?;
            self.in_def += 1;
            let body = self.suite()?;
            self.in_def -= 1;
            S::Def(name, Rc::new(UserFn { params, body }))
        } else if self.kw(Kw::For) {
            let vars = self.targets()?;
            if !self.kw(Kw::In) {
                return self.err("expected 'in' in the for statement");
            }
            let iter = self.expr()?;
            self.expect(Sym::Colon)?;
            S::For(vars, iter, self.suite()?)
        } else if self.kw(Kw::If) {
            let mut arms = vec![];
            loop {
                let cond = self.expr()?;
                self.expect(Sym::Colon)?;
                arms.push((cond, self.suite()?));
                self.skip_newlines();
                if !self.kw(Kw::Elif) {
                    break;
                }
            }
            let otherwise = if self.kw(Kw::Else) {
                self.expect(Sym::Colon)?;
                self.suite()?
            } else {
                vec![]
            };
            S::If(arms, otherwise)
        } else {
            let st = self.simple_stmt()?;
            self.end_of_stmt()?;
            return Ok(st);
        };
        Ok(Stmt { line, kind })
    }
    fn simple_stmt(&mut self) -> Res<Stmt> {
        let line = self.line();
        if let Tok::Unsupported(w) = self.peek() {
            return fail_at(line, unsupported(w));
        }
        let kind = if self.kw(Kw::Return) {
            if self.in_def == 0 {
                return fail_at(line, "`return` outside a function");
            }
            if matches!(self.peek(), Tok::Newline | Tok::Dedent | Tok::End) {
                S::Return(None)
            } else {
                S::Return(Some(self.expr()?))
            }
        } else if self.kw(Kw::Pass) {
            S::Pass
        } else if let (Tok::Name(first), Some(Tok::Sym(s))) = (self.peek().clone(), self.peek2()) {
            let aug = match s {
                Sym::AddEq => Some(BinOp::Add),
                Sym::SubEq => Some(BinOp::Sub),
                Sym::MulEq => Some(BinOp::Mul),
                Sym::DivEq => Some(BinOp::Div),
                _ => None,
            };
            if *s == Sym::Assign {
                self.pos += 2;
                S::Assign(vec![first], self.expr()?)
            } else if let Some(op) = aug {
                self.pos += 2;
                S::AugAssign(first, op, self.expr()?)
            } else if *s == Sym::Comma {
                let save = self.pos;
                match self.targets() {
                    Ok(names) if self.sym(Sym::Assign) => S::Assign(names, self.expr()?),
                    _ => {
                        self.pos = save;
                        S::Expr(self.expr()?)
                    }
                }
            } else {
                let e = self.expr()?;
                if self.peek() == &Tok::Sym(Sym::Assign) {
                    return fail_at(
                        line,
                        format!(
                            "assigning into an item (`d[\"k\"] = v`) is not supported: build the value whole; see {DOC}"
                        ),
                    );
                }
                S::Expr(e)
            }
        } else {
            S::Expr(self.expr()?)
        };
        Ok(Stmt { line, kind })
    }
    fn call_args(&mut self) -> Res<(Vec<Expr>, Vec<(String, Expr)>)> {
        let (mut args, mut kwargs) = (vec![], vec![]);
        while !self.sym(Sym::RParen) {
            if let (Tok::Name(n), Some(Tok::Sym(Sym::Assign))) = (self.peek().clone(), self.peek2())
            {
                self.pos += 2;
                if kwargs.iter().any(|(k, _)| *k == n) {
                    return fail_at(self.line(), format!("keyword argument '{n}' given twice"));
                }
                kwargs.push((n, self.expr()?));
            } else if matches!(self.peek(), Tok::Sym(Sym::Mul | Sym::Pow)) {
                return fail_at(self.line(), unsupported("*args / **kwargs"));
            } else if kwargs.is_empty() {
                args.push(self.expr()?);
            } else {
                return self.err("positional argument after keyword arguments");
            }
            if !self.sym(Sym::Comma) {
                self.expect(Sym::RParen)?;
                break;
            }
        }
        Ok((args, kwargs))
    }
    fn expr(&mut self) -> Res<Expr> {
        let e = self.prec(1)?;
        if self.kw(Kw::If) {
            let line = self.line();
            let cond = self.prec(1)?;
            if !self.kw(Kw::Else) {
                return self.err("expected 'else' in the conditional expression");
            }
            let alt = self.expr()?;
            return Ok(Expr {
                line,
                kind: X::Cond(Box::new(cond), Box::new(e), Box::new(alt)),
            });
        }
        Ok(e)
    }
    fn prec(&mut self, min: u8) -> Res<Expr> {
        self.depth += 1;
        if self.depth > 2 * MAX_NEST {
            return fail_at(
                self.line(),
                format!("expression nested deeper than {}", 2 * MAX_NEST),
            );
        }
        let e = self.prec_inner(min);
        self.depth -= 1;
        e
    }
    fn prec_inner(&mut self, min: u8) -> Res<Expr> {
        let mut lhs = self.primary()?;
        let mut compared = false;
        loop {
            let opline = self.line();
            if self.sym(Sym::LBrack) {
                let idx = self.expr()?;
                if self.peek() == &Tok::Sym(Sym::Colon) {
                    return fail_at(opline, unsupported("slicing a[i:j]"));
                }
                self.expect(Sym::RBrack)?;
                lhs = Expr {
                    line: opline,
                    kind: X::Index(Box::new(lhs), Box::new(idx)),
                };
                continue;
            }
            let op = match self.peek() {
                Tok::Kw(Kw::Or) => BinOp::Or,
                Tok::Kw(Kw::And) => BinOp::And,
                Tok::Sym(Sym::Eq) => BinOp::Eq,
                Tok::Sym(Sym::Ne) => BinOp::Ne,
                Tok::Sym(Sym::Lt) => BinOp::Lt,
                Tok::Sym(Sym::Le) => BinOp::Le,
                Tok::Sym(Sym::Gt) => BinOp::Gt,
                Tok::Sym(Sym::Ge) => BinOp::Ge,
                Tok::Sym(Sym::Add) => BinOp::Add,
                Tok::Sym(Sym::Sub) => BinOp::Sub,
                Tok::Sym(Sym::Mul) => BinOp::Mul,
                Tok::Sym(Sym::Div) => BinOp::Div,
                Tok::Sym(Sym::FloorDiv) => BinOp::FloorDiv,
                Tok::Sym(Sym::Mod) => BinOp::Mod,
                Tok::Sym(Sym::Pow) => BinOp::Pow,
                _ => break,
            };
            let p = op.prec();
            if p < min {
                break;
            }
            if p == 4 {
                if compared {
                    return fail_at(opline, "chained comparison: write `a < b and b < c`");
                }
                compared = true;
            }
            self.pos += 1;
            // `**` is right-associative and binds its right operand's unary minus
            let rhs = self.prec(if op == BinOp::Pow { p } else { p + 1 })?;
            lhs = Expr {
                line: opline,
                kind: X::Bin(op, Box::new(lhs), Box::new(rhs)),
            };
        }
        Ok(lhs)
    }
    fn primary(&mut self) -> Res<Expr> {
        let line = self.line();
        let kind = match self.take() {
            Tok::Num(n) => X::Lit(Value::Num(n)),
            Tok::Str(s) => X::Lit(Value::Str(s)),
            Tok::FStr(parts) => {
                let mut pieces = vec![];
                for p in parts {
                    pieces.push(match p {
                        FPart::Lit(s) => FPiece::Lit(s),
                        FPart::Code(code, precision) => {
                            let mut sub = AstParser {
                                tokens: lex(&code, line)?,
                                pos: 0,
                                depth: self.depth,
                                in_def: 0,
                            };
                            let e = sub.expr()?;
                            if !matches!(sub.peek(), Tok::Newline | Tok::End) {
                                return sub.err("expected '}' after the f-string value");
                            }
                            FPiece::Val(e, precision)
                        }
                    });
                }
                X::FStr(pieces)
            }
            Tok::Kw(Kw::True) => X::Lit(Value::Bool(true)),
            Tok::Kw(Kw::False) => X::Lit(Value::Bool(false)),
            Tok::Kw(Kw::None) => X::Lit(Value::None),
            Tok::Kw(Kw::Not) => X::Unary(UnOp::Not, Box::new(self.prec(4)?)),
            Tok::Sym(Sym::Sub) => X::Unary(UnOp::Neg, Box::new(self.prec(8)?)),
            Tok::Sym(Sym::Add) => X::Unary(UnOp::Pos, Box::new(self.prec(8)?)),
            Tok::Sym(Sym::LBrace) => {
                let mut pairs = vec![];
                while !self.sym(Sym::RBrace) {
                    let k = self.expr()?;
                    self.expect(Sym::Colon)?;
                    let v = self.expr()?;
                    if self.peek() == &Tok::Kw(Kw::For) {
                        return fail_at(self.line(), unsupported("dict comprehension"));
                    }
                    pairs.push((k, v));
                    if !self.sym(Sym::Comma) {
                        self.expect(Sym::RBrace)?;
                        break;
                    }
                }
                X::Dict(pairs)
            }
            Tok::Sym(open @ (Sym::LParen | Sym::LBrack)) => {
                let close = if open == Sym::LParen {
                    Sym::RParen
                } else {
                    Sym::RBrack
                };
                if self.sym(close) {
                    X::List(vec![])
                } else {
                    let first = self.expr()?;
                    if open == Sym::LBrack && self.kw(Kw::For) {
                        let vars = self.targets()?;
                        if !self.kw(Kw::In) {
                            return self.err("expected 'in' in the list comprehension");
                        }
                        let iter = self.prec(1)?;
                        let cond = if self.kw(Kw::If) {
                            Some(Box::new(self.prec(1)?))
                        } else {
                            None
                        };
                        self.expect(Sym::RBrack)?;
                        X::Comp {
                            item: Box::new(first),
                            vars,
                            iter: Box::new(iter),
                            cond,
                        }
                    } else if self.sym(Sym::Comma) {
                        let mut items = vec![first];
                        while !self.sym(close) {
                            items.push(self.expr()?);
                            if !self.sym(Sym::Comma) {
                                self.expect(close)?;
                                break;
                            }
                        }
                        X::List(items)
                    } else {
                        self.expect(close)?;
                        if open == Sym::LBrack {
                            X::List(vec![first])
                        } else {
                            return Ok(first);
                        }
                    }
                }
            }
            Tok::Name(name) => {
                if self.sym(Sym::LParen) {
                    let (a, k) = self.call_args()?;
                    X::Call(name, a, k)
                } else {
                    X::Var(name)
                }
            }
            _ => {
                self.pos -= 1;
                return self.err("expected an expression");
            }
        };
        Ok(Expr { line, kind })
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Name(n) => format!("name '{n}'"),
        Tok::Kw(k) => format!("'{}'", KWS.iter().find(|x| x.1 == *k).unwrap().0),
        Tok::Unsupported(w) => format!("'{w}'"),
        Tok::Num(n) => format!("number {n}"),
        Tok::Str(_) | Tok::FStr(_) => "a string".into(),
        Tok::Sym(s) => format!("'{}'", SYMS.iter().find(|x| x.1 == *s).unwrap().0),
        Tok::Newline => "end of line".into(),
        Tok::Indent => "an indented line".into(),
        Tok::Dedent => "the end of a block".into(),
        Tok::End => "end of script".into(),
    }
}

/// A value; lists and dicts remember the line that built them, for the source map.
#[derive(Clone)]
enum Value {
    None,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Value>, usize),
    Dict(BTreeMap<String, Value>, usize),
}
impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Value::None => "None",
            Value::Bool(_) => "a boolean",
            Value::Num(_) => "a number",
            Value::Str(_) => "a string",
            Value::List(..) => "a list",
            Value::Dict(..) => "a dict",
        }
    }
    fn num(&self) -> Result<f64, String> {
        match self {
            Value::Num(n) => Ok(*n),
            v => Err(format!("expected a number, got {}", v.kind())),
        }
    }
    fn whole(&self) -> Result<i64, String> {
        let n = self.num()?;
        if n.fract() != 0. || n.abs() > 9e15 {
            return Err(format!("expected a whole number, got {n}"));
        }
        Ok(n as i64)
    }
    fn truth(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.,
            Value::Str(s) => !s.is_empty(),
            Value::List(a, _) => !a.is_empty(),
            Value::Dict(d, _) => !d.is_empty(),
        }
    }
    fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::None, Value::None) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::List(a, _), Value::List(b, _)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
            }
            (Value::Dict(a, _), Value::Dict(b, _)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|((ka, va), (kb, vb))| ka == kb && va.same(vb))
            }
            _ => false,
        }
    }
    /// The text `str()` and f-strings give.
    fn text(&self) -> Result<String, String> {
        match self {
            Value::None => Ok("None".into()),
            Value::Bool(b) => Ok(if *b { "True" } else { "False" }.into()),
            Value::Num(n) => Ok(J::Num(*n).dump()),
            Value::Str(s) => Ok(s.clone()),
            v => Err(format!("cannot turn {} into text", v.kind())),
        }
    }
}
fn finite(x: f64) -> Result<Value, String> {
    if x.is_finite() {
        Ok(Value::Num(x))
    } else {
        Err("the result is not a finite number".into())
    }
}

#[derive(Clone, Copy)]
enum Builtin {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sqrt,
    Abs,
    Min,
    Max,
    Floor,
    Ceil,
    Round,
    Pow,
    Exp,
    Log,
    Radians,
    Degrees,
    Range,
    Len,
    Sum,
    Enumerate,
    Zip,
    Lerp,
    Clamp,
    Smoothstep,
    Str,
    Int,
    Float,
}
/// Name, builtin, fewest and most positional arguments.
const BUILTINS: [(&str, Builtin, usize, usize); 30] = [
    ("sin", Builtin::Sin, 1, 1),
    ("cos", Builtin::Cos, 1, 1),
    ("tan", Builtin::Tan, 1, 1),
    ("asin", Builtin::Asin, 1, 1),
    ("acos", Builtin::Acos, 1, 1),
    ("atan", Builtin::Atan, 1, 1),
    ("atan2", Builtin::Atan2, 2, 2),
    ("sqrt", Builtin::Sqrt, 1, 1),
    ("abs", Builtin::Abs, 1, 1),
    ("min", Builtin::Min, 1, usize::MAX),
    ("max", Builtin::Max, 1, usize::MAX),
    ("floor", Builtin::Floor, 1, 1),
    ("ceil", Builtin::Ceil, 1, 1),
    ("round", Builtin::Round, 1, 2),
    ("pow", Builtin::Pow, 2, 2),
    ("exp", Builtin::Exp, 1, 1),
    ("log", Builtin::Log, 1, 2),
    ("radians", Builtin::Radians, 1, 1),
    ("degrees", Builtin::Degrees, 1, 1),
    ("range", Builtin::Range, 1, 3),
    ("len", Builtin::Len, 1, 1),
    ("sum", Builtin::Sum, 1, 1),
    ("enumerate", Builtin::Enumerate, 1, 2),
    ("zip", Builtin::Zip, 1, usize::MAX),
    ("lerp", Builtin::Lerp, 3, 3),
    ("clamp", Builtin::Clamp, 3, 3),
    ("smoothstep", Builtin::Smoothstep, 3, 3),
    ("str", Builtin::Str, 1, 1),
    ("int", Builtin::Int, 1, 1),
    ("float", Builtin::Float, 1, 1),
];

fn list(v: &Value) -> Result<&[Value], String> {
    match v {
        Value::List(a, _) => Ok(a),
        v => Err(format!("expected a list, got {}", v.kind())),
    }
}

fn builtin(b: Builtin, a: &[Value], line: usize) -> Result<Value, String> {
    let n = |i: usize| a[i].num();
    let domain = |ok: bool, x: f64| {
        if ok {
            Ok(x)
        } else {
            Err(format!("{x} is outside the function's domain"))
        }
    };
    let x = match b {
        Builtin::Sin => n(0)?.sin(),
        Builtin::Cos => n(0)?.cos(),
        Builtin::Tan => n(0)?.tan(),
        Builtin::Asin => domain(n(0)?.abs() <= 1., n(0)?)?.asin(),
        Builtin::Acos => domain(n(0)?.abs() <= 1., n(0)?)?.acos(),
        Builtin::Atan => n(0)?.atan(),
        Builtin::Atan2 => n(0)?.atan2(n(1)?),
        Builtin::Sqrt => domain(n(0)? >= 0., n(0)?)?.sqrt(),
        Builtin::Abs => n(0)?.abs(),
        Builtin::Min | Builtin::Max => {
            let items = if a.len() == 1 { list(&a[0])? } else { a };
            let mut it = items.iter().map(Value::num);
            let first = it.next().ok_or("min/max of an empty list")??;
            it.try_fold(first, |m, x| {
                let x = x?;
                Ok::<f64, String>(if matches!(b, Builtin::Min) {
                    m.min(x)
                } else {
                    m.max(x)
                })
            })?
        }
        Builtin::Floor => n(0)?.floor(),
        Builtin::Ceil => n(0)?.ceil(),
        Builtin::Round => {
            let scale = 10f64.powi(a.get(1).map(Value::whole).transpose()?.unwrap_or(0) as i32);
            (n(0)? * scale).round_ties_even() / scale
        }
        Builtin::Pow => n(0)?.powf(n(1)?),
        Builtin::Exp => n(0)?.exp(),
        Builtin::Log => {
            let x = domain(n(0)? > 0., n(0)?)?;
            match a.get(1) {
                None => x.ln(),
                Some(base) => x.ln() / domain(base.num()? > 0., base.num()?)?.ln(),
            }
        }
        Builtin::Radians => n(0)?.to_radians(),
        Builtin::Degrees => n(0)?.to_degrees(),
        Builtin::Range => {
            let w: Vec<i64> = a.iter().map(Value::whole).collect::<Result<_, _>>()?;
            let (start, stop, step) = match w[..] {
                [stop] => (0, stop, 1),
                [start, stop] => (start, stop, 1),
                [start, stop, step] => (start, stop, step),
                _ => unreachable!("arity is checked"),
            };
            if step == 0 {
                return Err("range() step must not be 0".into());
            }
            let count = ((stop - start + step - step.signum()) / step).max(0) as u64;
            if count > MAX_STEPS {
                return Err(format!(
                    "range() of {count} items exceeds the {MAX_STEPS} step cap"
                ));
            }
            let items = (0..count as i64).map(|i| Value::Num((start + i * step) as f64));
            return Ok(Value::List(items.collect(), line));
        }
        Builtin::Len => match &a[0] {
            Value::List(x, _) => x.len() as f64,
            Value::Dict(x, _) => x.len() as f64,
            Value::Str(x) => x.chars().count() as f64,
            v => return Err(format!("len() of {}", v.kind())),
        },
        Builtin::Sum => list(&a[0])?
            .iter()
            .try_fold(0., |s, x| x.num().map(|x| s + x))?,
        Builtin::Enumerate => {
            let start = a.get(1).map(Value::whole).transpose()?.unwrap_or(0);
            let pairs = list(&a[0])?.iter().enumerate().map(|(i, v)| {
                Value::List(vec![Value::Num((start + i as i64) as f64), v.clone()], line)
            });
            return Ok(Value::List(pairs.collect(), line));
        }
        Builtin::Zip => {
            let lists: Vec<&[Value]> = a.iter().map(list).collect::<Result<_, _>>()?;
            let len = lists.iter().map(|l| l.len()).min().unwrap_or(0);
            let rows =
                (0..len).map(|i| Value::List(lists.iter().map(|l| l[i].clone()).collect(), line));
            return Ok(Value::List(rows.collect(), line));
        }
        Builtin::Lerp => n(0)? + (n(1)? - n(0)?) * n(2)?,
        Builtin::Clamp => n(0)?.max(n(1)?).min(n(2)?),
        Builtin::Smoothstep => {
            let (e0, e1) = (n(0)?, n(1)?);
            if e0 == e1 {
                return Err("smoothstep() edges must differ".into());
            }
            let t = ((n(2)? - e0) / (e1 - e0)).clamp(0., 1.);
            t * t * (3. - 2. * t)
        }
        Builtin::Str => return a[0].text().map(Value::Str),
        Builtin::Int | Builtin::Float => {
            let x = match &a[0] {
                Value::Str(s) => s
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| format!("cannot read a number from {s:?}"))?,
                v => v.num()?,
            };
            if matches!(b, Builtin::Int) {
                x.trunc()
            } else {
                x
            }
        }
    };
    finite(x)
}

/// The op a constructor name stands for: the op itself, or its hyphens written as underscores.
fn op_named(name: &str) -> Option<String> {
    let ext: Vec<String> = crate::ext::current()
        .map(|r| r.ops().iter().map(|h| h.spec().op.to_owned()).collect())
        .unwrap_or_default();
    crate::ops::OPS
        .iter()
        .map(|d| d.name.to_owned())
        .chain(ext)
        .find(|op| op.replace('-', "_") == name)
}

type Scope = BTreeMap<String, Value>;
enum Flow {
    Next,
    Return(Value),
}
struct Env {
    scopes: Vec<Scope>,
    funcs: BTreeMap<String, Rc<UserFn>>,
    steps: u64,
    calls: usize,
    last: Option<(Value, usize)>,
}
impl Env {
    fn tick(&mut self, n: u64, line: usize) -> Res<()> {
        self.steps += n;
        if self.steps > MAX_STEPS {
            return fail_at(
                line,
                format!(
                    "evaluation exceeds {MAX_STEPS} steps (a loop that is too large or endless?)"
                ),
            );
        }
        Ok(())
    }
    fn get(&self, name: &str) -> Option<Value> {
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }
    fn bind(&mut self, names: &[String], v: Value, line: usize) -> Res<()> {
        let scope = self.scopes.last_mut().unwrap();
        if let [name] = names {
            scope.insert(name.clone(), v);
            return Ok(());
        }
        match v {
            Value::List(items, _) if items.len() == names.len() => {
                for (n, v) in names.iter().zip(items) {
                    scope.insert(n.clone(), v);
                }
                Ok(())
            }
            v => fail_at(
                line,
                format!("cannot unpack {} into {} names", v.kind(), names.len()),
            ),
        }
    }
    fn exec(&mut self, body: &[Stmt]) -> Res<Flow> {
        for st in body {
            let line = st.line;
            self.tick(1, line)?;
            match &st.kind {
                S::Assign(names, e) => {
                    let v = self.eval(e)?;
                    self.bind(names, v, line)?;
                }
                S::AugAssign(name, op, e) => {
                    let rhs = self.eval(e)?;
                    // `xs += [v]` extends in place: rebuilding would cost the whole list per item
                    if let (BinOp::Add, Value::List(more, _)) = (op, &rhs)
                        && let Some(Value::List(items, _)) =
                            self.scopes.last_mut().unwrap().get_mut(name)
                    {
                        items.extend(more.iter().cloned());
                        self.tick(more.len() as u64, line)?;
                        continue;
                    }
                    let cur = self.get(name).ok_or_else(|| Fail {
                        line,
                        what: format!("unknown name '{name}'"),
                    })?;
                    let v = self.binary(*op, cur, rhs, line)?;
                    self.bind(std::slice::from_ref(name), v, line)?;
                }
                S::Def(name, f) => {
                    self.funcs.insert(name.clone(), f.clone());
                }
                S::For(vars, e, inner) => {
                    let Value::List(items, _) = self.eval(e)? else {
                        return fail_at(line, "a for statement needs a list (or range(...))");
                    };
                    for item in items {
                        self.bind(vars, item, line)?;
                        if let Flow::Return(v) = self.exec(inner)? {
                            return Ok(Flow::Return(v));
                        }
                    }
                }
                S::If(arms, otherwise) => {
                    let mut chosen = otherwise;
                    for (cond, b) in arms {
                        if self.eval(cond)?.truth() {
                            chosen = b;
                            break;
                        }
                    }
                    if let Flow::Return(v) = self.exec(chosen)? {
                        return Ok(Flow::Return(v));
                    }
                }
                S::Return(e) => {
                    let v = match e {
                        Some(e) => self.eval(e)?,
                        None => Value::None,
                    };
                    return Ok(Flow::Return(v));
                }
                S::Expr(e) => {
                    let v = self.eval(e)?;
                    if self.calls == 0 {
                        self.last = Some((v, line));
                    }
                }
                S::Pass => {}
            }
        }
        Ok(Flow::Next)
    }
    fn binary(&mut self, op: BinOp, l: Value, r: Value, line: usize) -> Res<Value> {
        let at = |what: String| Fail { line, what };
        let num = |l: &Value, r: &Value| -> Res<(f64, f64)> {
            match (l, r) {
                (Value::Num(a), Value::Num(b)) => Ok((*a, *b)),
                _ => fail_at(
                    line,
                    format!("cannot apply the operator to {} and {}", l.kind(), r.kind()),
                ),
            }
        };
        let v = match (op, &l, &r) {
            (BinOp::Add, Value::Str(a), Value::Str(b)) => {
                self.tick((a.len() + b.len()) as u64 / 64, line)?;
                Value::Str(format!("{a}{b}"))
            }
            (BinOp::Add, Value::List(a, _), Value::List(b, _)) => {
                self.tick((a.len() + b.len()) as u64, line)?;
                Value::List(a.iter().chain(b).cloned().collect(), line)
            }
            (BinOp::Eq, ..) => Value::Bool(l.same(&r)),
            (BinOp::Ne, ..) => Value::Bool(!l.same(&r)),
            (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, Value::Str(a), Value::Str(b)) => {
                Value::Bool(match op {
                    BinOp::Lt => a < b,
                    BinOp::Le => a <= b,
                    BinOp::Gt => a > b,
                    _ => a >= b,
                })
            }
            _ => {
                let (a, b) = num(&l, &r)?;
                let nonzero = |b: f64| {
                    if b == 0. {
                        Err(at("division by zero".into()))
                    } else {
                        Ok(b)
                    }
                };
                match op {
                    BinOp::Add => finite(a + b).map_err(at)?,
                    BinOp::Sub => finite(a - b).map_err(at)?,
                    BinOp::Mul => finite(a * b).map_err(at)?,
                    BinOp::Div => finite(a / nonzero(b)?).map_err(at)?,
                    BinOp::FloorDiv => finite((a / nonzero(b)?).floor()).map_err(at)?,
                    BinOp::Mod => finite(a - b * (a / nonzero(b)?).floor()).map_err(at)?,
                    BinOp::Pow => finite(a.powf(b)).map_err(at)?,
                    BinOp::Lt => Value::Bool(a < b),
                    BinOp::Le => Value::Bool(a <= b),
                    BinOp::Gt => Value::Bool(a > b),
                    BinOp::Ge => Value::Bool(a >= b),
                    BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or => {
                        unreachable!("handled before")
                    }
                }
            }
        };
        Ok(v)
    }
    fn eval(&mut self, e: &Expr) -> Res<Value> {
        let line = e.line;
        self.tick(1, line)?;
        let at = |what: String| Fail { line, what };
        Ok(match &e.kind {
            X::Lit(v) => v.clone(),
            X::FStr(pieces) => {
                let mut s = String::new();
                for p in pieces {
                    match p {
                        FPiece::Lit(t) => s.push_str(t),
                        FPiece::Val(x, None) => s.push_str(&self.eval(x)?.text().map_err(at)?),
                        FPiece::Val(x, Some(p)) => {
                            let n = self.eval(x)?.num().map_err(at)?;
                            s.push_str(&format!("{n:.p$}"));
                        }
                    }
                }
                Value::Str(s)
            }
            X::Var(name) => match (self.get(name), name.as_str()) {
                (Some(v), _) => v,
                (None, "pi") => Value::Num(std::f64::consts::PI),
                (None, "tau") => Value::Num(std::f64::consts::TAU),
                (None, _) => return fail_at(line, format!("unknown name '{name}'")),
            },
            X::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for x in items {
                    out.push(self.eval(x)?);
                }
                Value::List(out, line)
            }
            X::Comp {
                item,
                vars,
                iter,
                cond,
            } => {
                let Value::List(src, _) = self.eval(iter)? else {
                    return fail_at(line, "a list comprehension needs a list (or range(...))");
                };
                self.scopes.push(Scope::new());
                let out = self.comprehension(item, vars, src, cond.as_deref(), line);
                self.scopes.pop();
                Value::List(out?, line)
            }
            X::Dict(pairs) => {
                let mut d = BTreeMap::new();
                for (k, v) in pairs {
                    let Value::Str(k) = self.eval(k)? else {
                        return fail_at(line, "dict keys must be strings");
                    };
                    let v = self.eval(v)?;
                    d.insert(k, v);
                }
                Value::Dict(d, line)
            }
            X::Unary(op, x) => {
                let v = self.eval(x)?;
                match op {
                    UnOp::Not => Value::Bool(!v.truth()),
                    UnOp::Neg => Value::Num(-v.num().map_err(at)?),
                    UnOp::Pos => Value::Num(v.num().map_err(at)?),
                }
            }
            X::Bin(BinOp::And, l, r) => {
                let l = self.eval(l)?;
                if l.truth() { self.eval(r)? } else { l }
            }
            X::Bin(BinOp::Or, l, r) => {
                let l = self.eval(l)?;
                if l.truth() { l } else { self.eval(r)? }
            }
            X::Bin(op, l, r) => {
                let (l, r) = (self.eval(l)?, self.eval(r)?);
                self.binary(*op, l, r, line)?
            }
            X::Cond(cond, yes, no) => {
                if self.eval(cond)?.truth() {
                    self.eval(yes)?
                } else {
                    self.eval(no)?
                }
            }
            X::Call(name, args, kwargs) => {
                let mut a = Vec::with_capacity(args.len());
                for x in args {
                    a.push(self.eval(x)?);
                }
                let mut k = BTreeMap::new();
                for (key, x) in kwargs {
                    k.insert(key.clone(), self.eval(x)?);
                }
                self.call(name, a, k, line)?
            }
            X::Index(base, idx) => {
                let (b, i) = (self.eval(base)?, self.eval(idx)?);
                match b {
                    Value::List(items, _) => {
                        let n = i.whole().map_err(at)?;
                        let at_n = if n < 0 { items.len() as i64 + n } else { n };
                        match items
                            .into_iter()
                            .nth(at_n.max(0) as usize)
                            .filter(|_| at_n >= 0)
                        {
                            Some(v) => v,
                            None => return fail_at(line, format!("list index {n} out of range")),
                        }
                    }
                    Value::Str(s) => {
                        let n = i.whole().map_err(at)?;
                        let chars: Vec<char> = s.chars().collect();
                        let at_n = if n < 0 { chars.len() as i64 + n } else { n };
                        match chars.get(at_n.max(0) as usize).filter(|_| at_n >= 0) {
                            Some(c) => Value::Str(c.to_string()),
                            None => return fail_at(line, format!("string index {n} out of range")),
                        }
                    }
                    Value::Dict(mut d, _) => {
                        let Value::Str(key) = i else {
                            return fail_at(line, "dict keys are strings");
                        };
                        d.remove(&key)
                            .ok_or_else(|| at(format!("no key '{key}'")))?
                    }
                    v => return fail_at(line, format!("cannot index {}", v.kind())),
                }
            }
        })
    }
    fn comprehension(
        &mut self,
        item: &Expr,
        vars: &[String],
        src: Vec<Value>,
        cond: Option<&Expr>,
        line: usize,
    ) -> Res<Vec<Value>> {
        let mut out = Vec::with_capacity(src.len());
        for v in src {
            self.bind(vars, v, line)?;
            if let Some(c) = cond
                && !self.eval(c)?.truth()
            {
                continue;
            }
            out.push(self.eval(item)?);
        }
        Ok(out)
    }
    fn call(&mut self, name: &str, a: Vec<Value>, k: Scope, line: usize) -> Res<Value> {
        if let Some(f) = self.funcs.get(name).cloned() {
            if a.len() > f.params.len() {
                return fail_at(
                    line,
                    format!(
                        "{name}() takes {} arguments, got {}",
                        f.params.len(),
                        a.len()
                    ),
                );
            }
            if let Some(bad) = k
                .keys()
                .find(|key| !f.params.iter().any(|(p, _)| p == *key))
            {
                return fail_at(line, format!("{name}() has no parameter '{bad}'"));
            }
            let mut local = Scope::new();
            let mut a = a.into_iter();
            let mut k = k;
            for (p, default) in &f.params {
                let v = match (a.next(), k.remove(p), default) {
                    (Some(_), Some(_), _) => {
                        return fail_at(line, format!("{name}() got '{p}' twice"));
                    }
                    (Some(v), None, _) | (None, Some(v), _) => v,
                    (None, None, Some(d)) => self.eval(d)?,
                    (None, None, None) => {
                        return fail_at(line, format!("{name}() is missing argument '{p}'"));
                    }
                };
                local.insert(p.clone(), v);
            }
            if self.calls >= MAX_CALLS {
                return fail_at(
                    line,
                    format!("calls nested deeper than {MAX_CALLS} (endless recursion?)"),
                );
            }
            self.calls += 1;
            self.scopes.push(local);
            let flow = self.exec(&f.body);
            self.scopes.pop();
            self.calls -= 1;
            return Ok(match flow? {
                Flow::Return(v) => v,
                Flow::Next => Value::None,
            });
        }
        if let Some((_, b, lo, hi)) = BUILTINS.iter().find(|x| x.0 == name) {
            if !k.is_empty() {
                return fail_at(line, format!("{name}() takes no keyword arguments"));
            }
            if a.len() < *lo || a.len() > *hi {
                let want = match (*lo, *hi) {
                    (lo, usize::MAX) => format!("at least {lo}"),
                    (lo, hi) if lo == hi => lo.to_string(),
                    (lo, hi) => format!("{lo} to {hi}"),
                };
                return fail_at(
                    line,
                    format!("{name}() takes {want} arguments, got {}", a.len()),
                );
            }
            let v = builtin(*b, &a, line).map_err(|e| Fail {
                line,
                what: format!("{name}(): {e}"),
            })?;
            if let Value::List(items, _) = &v {
                self.tick(items.len() as u64, line)?;
            }
            return Ok(v);
        }
        let op = if name == "dict" {
            None
        } else {
            Some(op_named(name))
        };
        match op {
            Some(None) => fail_at(
                line,
                format!("unknown function '{name}' (builtins and op constructors: {DOC})"),
            ),
            _ if !a.is_empty() => fail_at(line, format!("{name}() takes keyword arguments only")),
            Some(Some(_)) if k.contains_key("op") => fail_at(
                line,
                format!("{name}() sets op itself: drop the op argument"),
            ),
            Some(Some(op)) => {
                let mut k = k;
                k.insert("op".into(), Value::Str(op));
                Ok(Value::Dict(k, line))
            }
            None => Ok(Value::Dict(k, line)),
        }
    }
}

/// Request path -> line of the script that built the object or array there. Paths are normalised
/// to dots (`actors.2.model`), so `actors[2].model` and `actors.2.model` both find it. Empty for a
/// JSON job, which makes every decoration a no-op.
#[derive(Default)]
pub(crate) struct SourceMap(BTreeMap<String, usize>);
fn normalise(path: &str) -> String {
    path.replace('[', ".")
        .replace(']', "")
        .trim_start_matches('.')
        .to_owned()
}
impl SourceMap {
    fn line(&self, path: &str) -> Option<usize> {
        let mut p = normalise(path);
        loop {
            if let Some(l) = self.0.get(&p) {
                return Some(*l);
            }
            p.truncate(p.rfind('.').unwrap_or(0));
            if p.is_empty() {
                return self.0.get("").copied();
            }
        }
    }
    /// `err` with the script line of the request path it starts with, if it starts with one.
    pub(crate) fn decorate(&self, err: &str, op: &str) -> String {
        let Some((head, _)) = err.split_once(": ") else {
            return err.to_owned();
        };
        let path = head
            .strip_prefix(op)
            .filter(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
            .unwrap_or(head);
        let first = normalise(path);
        let first = first.split('.').next().unwrap_or("");
        // only a path the request has: a Windows path such as `C:\\x: ...` is not one
        let known = first.is_empty() || self.0.contains_key(first);
        match self.line(path).filter(|_| known) {
            Some(l) => format!("{err} (script line {l})"),
            None => err.to_owned(),
        }
    }
}

/// Converts the evaluated request, recording the building line of every path (a scalar takes its
/// container's line).
fn to_j(v: Value, path: &str, line: usize, depth: usize, map: &mut SourceMap) -> Res<J> {
    if depth > MAX_NEST {
        return fail_at(line, format!("request nested deeper than {MAX_NEST}"));
    }
    let child = |k: &str| {
        if path.is_empty() {
            k.to_owned()
        } else {
            format!("{path}.{k}")
        }
    };
    let (j, line) = match v {
        Value::None => (J::Null, line),
        Value::Bool(b) => (J::Bool(b), line),
        Value::Num(n) => (J::Num(n), line),
        Value::Str(s) => (J::Str(s), line),
        Value::List(items, at) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, x) in items.into_iter().enumerate() {
                out.push(to_j(x, &child(&i.to_string()), at, depth + 1, map)?);
            }
            (J::Arr(out), at)
        }
        Value::Dict(d, at) => {
            let mut out = BTreeMap::new();
            for (k, x) in d {
                let j = to_j(x, &child(&k), at, depth + 1, map)?;
                out.insert(k, j);
            }
            (J::Obj(out), at)
        }
    };
    map.0.insert(path.to_owned(), line);
    Ok(j)
}

/// Evaluates a job script into its request; an error is one line, `script line N: <what>`.
pub(crate) fn eval(src: &str) -> Result<(J, SourceMap), String> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let run = || -> Res<(J, SourceMap)> {
        let mut parser = AstParser {
            tokens: lex(src, 1)?,
            pos: 0,
            depth: 0,
            in_def: 0,
        };
        let program = parser.program()?;
        let mut env = Env {
            scopes: vec![Scope::new()],
            funcs: BTreeMap::new(),
            steps: 0,
            calls: 0,
            last: None,
        };
        env.exec(&program)?;
        let lines = src.lines().count().max(1);
        let Some((v, line)) = env.last else {
            return fail_at(
                lines,
                "the script has no expression statement: its last one gives the request",
            );
        };
        if !matches!(v, Value::Dict(..)) {
            return fail_at(
                line,
                format!(
                    "the last expression statement gives {}; the request must be a dict (dict(...), {{...}} or an op constructor such as shot(...))",
                    v.kind()
                ),
            );
        }
        let mut map = SourceMap::default();
        let j = to_j(v, "", line, 0, &mut map)?;
        let size = j.dump().len();
        if size > REQUEST_CAP {
            return fail_at(
                line,
                format!("the request is {size} bytes, over the 4 MiB request cap"),
            );
        }
        Ok((j, map))
    };
    // deep user recursion needs more stack than the main thread has on Windows
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, run)
            .expect("spawn the script thread")
            .join()
            .expect("the script thread does not panic")
    })
    .map_err(|f| format!("script line {}: {}", f.line, f.what))
}

/// A key written as `k=v`: an identifier the lexer reads as a plain name.
fn ident(k: &str) -> bool {
    k.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && matches!(word(k), Tok::Name(_))
}
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
/// Opening text, closing text and the `key=`-prefixed items of a container; `None` for a scalar.
fn parts(j: &J, top: bool) -> Option<(String, &'static str, Vec<(String, &J)>)> {
    match j {
        J::Arr(a) => Some((
            "[".into(),
            "]",
            a.iter().map(|v| (String::new(), v)).collect(),
        )),
        J::Obj(m) if m.keys().all(|k| ident(k)) => {
            let ctor = j["op"]
                .s()
                .ok()
                .filter(|_| top)
                .map(|op| op.replace('-', "_"))
                .filter(|c| op_named(c).is_some());
            let items = m.iter().filter(|(k, _)| ctor.is_none() || *k != "op");
            Some((
                format!("{}(", ctor.as_deref().unwrap_or("dict")),
                ")",
                items.map(|(k, v)| (format!("{k}="), v)).collect(),
            ))
        }
        J::Obj(m) => Some((
            "{".into(),
            "}",
            m.iter()
                .map(|(k, v)| (format!("{}: ", quote(k)), v))
                .collect(),
        )),
        J::Null | J::Bool(_) | J::Num(_) | J::Str(_) => None,
    }
}
fn scalar(j: &J) -> String {
    match j {
        J::Null => "None".into(),
        J::Bool(true) => "True".into(),
        J::Bool(false) => "False".into(),
        J::Str(s) => quote(s),
        j => j.dump(),
    }
}
fn flat(j: &J, top: bool) -> String {
    match parts(j, top) {
        None => scalar(j),
        Some((open, close, items)) => {
            let inner: Vec<String> = items
                .iter()
                .map(|(k, v)| format!("{k}{}", flat(v, false)))
                .collect();
            format!("{open}{}{close}", inner.join(", "))
        }
    }
}
/// One line when it fits in `WIDTH`, else one item per line, short items packed together.
fn block(j: &J, indent: usize, top: bool) -> String {
    let line = flat(j, top);
    let Some((open, close, items)) = parts(j, top) else {
        return line;
    };
    if indent + line.len() <= WIDTH || items.is_empty() {
        return line;
    }
    let pad = " ".repeat(indent + 4);
    let mut out = open;
    let mut row = String::new();
    for (k, v) in items {
        let piece = format!("{k}{},", block(v, indent + 4, false));
        if !row.is_empty()
            && (piece.contains('\n') || pad.len() + row.len() + piece.len() + 1 > WIDTH)
        {
            out.push_str(&format!("\n{pad}{row}"));
            row.clear();
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(&piece);
    }
    out.push_str(&format!("\n{pad}{row}\n{}{close}", " ".repeat(indent)));
    out
}
/// The request as script text, `op(...)` at the top when the op is known; evaluating it gives `j`.
pub(crate) fn print(j: &J) -> String {
    block(j, 0, true) + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Result<J, String> {
        eval(src).map(|(j, _)| j)
    }

    #[test]
    fn python_semantics_that_reach_the_request() {
        let j = run("x = None\nshot(a=x or 30, b=-2**2, c=not 1 and 0, d=7 // -2, e=-7 % 3, f=int(-2.7), g=round(2.5), h=f\"{1.5:.2f}+{'s'}\")").unwrap();
        assert_eq!(
            j.dump(),
            r#"{"a":30,"b":-4,"c":false,"d":-4,"e":2,"f":-2,"g":2,"h":"1.50+s","op":"shot"}"#
        );
    }

    #[test]
    fn errors_name_the_line() {
        assert_eq!(
            run("a = 1\nb = sqrt(-1)\ndict(a=b)").unwrap_err(),
            "script line 2: sqrt(): -1 is outside the function's domain"
        );
        assert!(run("dict(a=1\n").unwrap_err().starts_with("script line 1:"));
        assert!(
            run("x = 1 < 2 < 3\n")
                .unwrap_err()
                .contains("chained comparison")
        );
        assert!(
            run("def f(n):\n    return f(n)\nf(1)\n")
                .unwrap_err()
                .contains("deeper than")
        );
    }

    #[test]
    fn printer_keeps_awkward_keys_and_strings() {
        let j = crate::parse(br#"{"op":"clip-edit","bones":{"foot.L":[1,-0.5,1e-7],"in":"a\"\\b\nc\u0001"},"x":null}"#).unwrap();
        let text = print(&j);
        assert!(text.starts_with("clip_edit("), "{text}");
        assert_eq!(run(&text).unwrap().dump(), j.dump());
    }
}
