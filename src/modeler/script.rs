use super::build::{
    finish::finalize_part_mesh, merge_raw_meshes, mesh::build_analytic_shape,
    pattern::build_pattern,
};
use super::materials::{VOCAB, parse_srgb, srgb_to_linear_channel};
use super::types::{
    DeformTag, Dir, FinishOp, GrooveOp, GrooveProfileKind, GrooveTarget, PartFrame, PatternMode,
    RawMesh, RegionBound, ResolvedMaterial, ShapeSpec, SinkSpec, SliceOp,
};
use crate::discovery::suggest;
use crate::{J, Q, R, V};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

#[derive(Clone)]
pub struct ScriptPart {
    pub name: String,
    pub mesh: RawMesh,
    pub mat: String,
    pub deform: Option<DeformTag>,
    pub parent_bone: Option<String>,
}

#[derive(Clone)]
pub struct ScriptScene {
    pub parts: Vec<ScriptPart>,
    pub materials: BTreeMap<String, ResolvedMaterial>,
    pub pivot: Option<V>,
    pub landmarks: BTreeMap<String, V>,
}

#[derive(Clone)]
struct MeshValue {
    mesh: RawMesh,
    pivot: Option<V>,
    mat: String,
    deform: Option<DeformTag>,
    parent_bone: Option<String>,
    /// Per-vertex positions before move/rot/scale/merge, so physical roles project in object space.
    local: Option<Vec<V>>,
}

// Rebuilding topology invalidates the local frame. Rigid transforms preserve it.
fn live_local(m: &MeshValue) -> Option<&Vec<V>> {
    m.local.as_ref().filter(|l| l.len() == m.mesh.pos.len())
}

fn anchor(m: &mut MeshValue) {
    if live_local(m).is_none() {
        m.local = Some(m.mesh.pos.clone());
    }
}

fn project_local(m: &mut MeshValue) {
    let local = m.local.take().filter(|p| p.len() == m.mesh.pos.len());
    super::surfaces::project(&mut m.mesh, local);
}

#[derive(Clone)]
struct UserFn {
    params: Vec<(String, Option<Expr>)>,
    body: Vec<Stmt>,
}

#[derive(Clone)]
enum Value {
    None,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Value>),
    Dict(BTreeMap<String, Value>),
    Mesh(MeshValue),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Num(f64),
    Str(String),
    Sym(String),
    Newline,
    Indent,
    Dedent,
    End,
}

fn lex(source: &str) -> Result<Vec<(Tok, usize)>, String> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let chars: Vec<char> = source.chars().collect();
    let mut out: Vec<(Tok, usize)> = Vec::new();
    let (mut i, mut line, mut depth) = (0usize, 1usize, 0usize);
    let mut indents = vec![0usize];
    let mut at_line_start = true;

    while i < chars.len() {
        if at_line_start && depth == 0 {
            let mut col = 0usize;
            while i < chars.len() {
                match chars[i] {
                    ' ' => {
                        col += 1;
                        i += 1;
                    }
                    '\t' => {
                        col += 4;
                        i += 1;
                    }
                    '\r' => i += 1,
                    _ => break,
                }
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
                    return Err(format!("line {line}: inconsistent indentation"));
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
            if depth == 0 {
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
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '\'' || c == '"' {
            let quote = c;
            let start_line = line;
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' {
                    i += 1;
                    if i == chars.len() {
                        return Err(format!("line {start_line}: unfinished string escape"));
                    }
                    s.push(match chars[i] {
                        'n' => '\n',
                        't' => '\t',
                        x => x,
                    });
                } else {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    s.push(chars[i]);
                }
                i += 1;
            }
            if i == chars.len() {
                return Err(format!("line {start_line}: unterminated string"));
            }
            i += 1;
            out.push((Tok::Str(s), start_line));
        } else if c.is_ascii_digit()
            || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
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
            let n = text
                .parse::<f64>()
                .map_err(|_| format!("line {line}: invalid number {text:?}"))?;
            if !n.is_finite() {
                return Err(format!("line {line}: number must be finite"));
            }
            out.push((Tok::Num(n), line));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push((Tok::Name(chars[start..i].iter().collect()), line));
        } else {
            let two = if i + 1 < chars.len() {
                format!("{}{}", c, chars[i + 1])
            } else {
                String::new()
            };
            let op = if ["**", "//", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/="]
                .contains(&two.as_str())
            {
                i += 2;
                two
            } else {
                i += 1;
                c.to_string()
            };
            if matches!(op.as_str(), "(" | "[" | "{") {
                depth += 1;
            } else if matches!(op.as_str(), ")" | "]" | "}") {
                if depth == 0 {
                    return Err(format!("line {line}: unexpected closing bracket '{op}'"));
                }
                depth -= 1;
            }
            if op == ";" && depth == 0 {
                out.push((Tok::Newline, line));
            } else {
                out.push((Tok::Sym(op), line));
            }
        }
    }
    if depth != 0 {
        return Err(format!("line {line}: unclosed bracket"));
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

type KeywordArgs = Vec<(String, Expr)>;

#[allow(dead_code)]
#[derive(Clone)]
enum Expr {
    None(usize),
    Bool(bool, usize),
    Num(f64, usize),
    Str(String, usize),
    Var(String, usize),
    Splat(Box<Expr>, usize),
    List(Vec<Expr>, usize),
    ListComp {
        item: Box<Expr>,
        vars: Vec<String>,
        iter: Box<Expr>,
        cond: Option<Box<Expr>>,
        line: usize,
    },
    Dict(Vec<(Expr, Expr)>, usize),
    Unary(String, Box<Expr>, usize),
    Binary(String, Box<Expr>, Box<Expr>, usize),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>, usize),
    Pipe(Box<Expr>, String, Vec<Expr>, KeywordArgs, usize),
    Call(String, Vec<Expr>, KeywordArgs, usize),
    Attr(Box<Expr>, String, usize),
    Index(Box<Expr>, Box<Expr>, usize),
}

#[allow(dead_code)]
#[derive(Clone)]
enum Stmt {
    Assign(Vec<String>, Expr, usize),
    AugAssign(String, String, Expr, usize),
    Def(String, Vec<(String, Option<Expr>)>, Vec<Stmt>, usize),
    For(Vec<String>, Expr, Vec<Stmt>, usize),
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>, usize),
    Return(Expr, usize),
    Expr(Expr, usize),
}

/// Nested calls of script functions, as in job scripts. Endless recursion must be an error: a stack
/// overflow aborts the process, and with it every other job of the daemon.
const MAX_CALLS: usize = 200;
/// Nested brackets and signs in one expression.
const MAX_NEST: usize = 200;
/// Operators in one unbracketed expression. Each one is a level of the syntax tree.
const MAX_CHAIN: usize = 10_000;
/// Holds `MAX_CALLS` calls of `MAX_NEST` expressions. Reserved, not committed.
const STACK_BYTES: usize = 256 << 20;

struct AstParser {
    tokens: Vec<(Tok, usize)>,
    pos: usize,
    nest: usize,
}

impl AstParser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].0
    }
    fn peek_n(&self, k: usize) -> Option<&Tok> {
        self.tokens.get(self.pos + k).map(|x| &x.0)
    }
    fn line(&self) -> usize {
        self.tokens[self.pos].1
    }
    fn take(&mut self) -> Tok {
        let t = self.peek().clone();
        self.pos += 1;
        t
    }
    fn is_name(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if n == s)
    }
    fn eat_name(&mut self, s: &str) -> bool {
        if self.is_name(s) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn sym(&mut self, s: &str) -> bool {
        if self.peek() == &Tok::Sym(s.into()) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect_sym(&mut self, s: &str) -> Result<(), String> {
        if self.sym(s) {
            Ok(())
        } else {
            Err(format!("line {}: expected '{s}'", self.line()))
        }
    }
    fn expect_name(&mut self) -> Result<String, String> {
        let ln = self.line();
        match self.take() {
            Tok::Name(n) => Ok(n),
            t => Err(format!("line {ln}: expected identifier, got {t:?}")),
        }
    }
    fn skip_newlines(&mut self) {
        while self.peek() == &Tok::Newline {
            self.pos += 1;
        }
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        self.skip_newlines();
        while self.peek() != &Tok::End {
            stmts.push(self.parse_stmt()?);
            self.skip_newlines();
        }
        Ok(stmts)
    }

    fn parse_suite(&mut self) -> Result<Vec<Stmt>, String> {
        if self.peek() == &Tok::Newline {
            self.take();
            self.skip_newlines();
            if self.peek() != &Tok::Indent {
                return Err(format!("line {}: expected indented block", self.line()));
            }
            self.take();
            let mut stmts = Vec::new();
            self.skip_newlines();
            while !matches!(self.peek(), Tok::Dedent | Tok::End) {
                stmts.push(self.parse_stmt()?);
                self.skip_newlines();
            }
            if self.peek() == &Tok::Dedent {
                self.take();
            }
            Ok(stmts)
        } else {
            let st = self.parse_simple_stmt()?;
            if self.peek() == &Tok::Newline {
                self.take();
            }
            Ok(vec![st])
        }
    }

    fn parse_target_names(&mut self) -> Result<Vec<String>, String> {
        let paren = self.sym("(");
        let mut names = vec![self.expect_name()?];
        while self.sym(",") {
            if paren && self.peek() == &Tok::Sym(")".into()) {
                break;
            }
            names.push(self.expect_name()?);
        }
        if paren {
            self.expect_sym(")")?;
        }
        Ok(names)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        let ln = self.line();
        if self.eat_name("def") {
            let fname = self.expect_name()?;
            self.expect_sym("(")?;
            let mut params = Vec::new();
            if !self.sym(")") {
                loop {
                    let pname = self.expect_name()?;
                    let def = if self.sym("=") {
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    params.push((pname, def));
                    if self.sym(")") {
                        break;
                    }
                    self.expect_sym(",")?;
                    if self.sym(")") {
                        break;
                    }
                }
            }
            if self.sym("=") {
                let body_expr = self.parse_expr()?;
                if self.peek() == &Tok::Newline {
                    self.take();
                }
                return Ok(Stmt::Def(
                    fname,
                    params,
                    vec![Stmt::Return(body_expr, ln)],
                    ln,
                ));
            }
            self.expect_sym(":")?;
            let body = self.parse_suite()?;
            return Ok(Stmt::Def(fname, params, body, ln));
        }
        if self.eat_name("for") {
            let vars = self.parse_target_names()?;
            if !self.eat_name("in") {
                return Err(format!("line {}: expected 'in' in for loop", self.line()));
            }
            let iter = self.parse_expr()?;
            self.expect_sym(":")?;
            let body = self.parse_suite()?;
            return Ok(Stmt::For(vars, iter, body, ln));
        }
        if self.eat_name("if") {
            let cond = self.parse_expr()?;
            self.expect_sym(":")?;
            let body = self.parse_suite()?;
            let mut arms = vec![(cond, body)];
            self.skip_newlines();
            while self.eat_name("elif") {
                let c = self.parse_expr()?;
                self.expect_sym(":")?;
                let b = self.parse_suite()?;
                arms.push((c, b));
                self.skip_newlines();
            }
            let else_body = if self.eat_name("else") {
                self.expect_sym(":")?;
                self.parse_suite()?
            } else {
                Vec::new()
            };
            return Ok(Stmt::If(arms, else_body, ln));
        }
        let st = self.parse_simple_stmt()?;
        if !matches!(self.peek(), Tok::Newline | Tok::Dedent | Tok::End) {
            return Err(format!("line {}: expected end of statement", self.line()));
        }
        if self.peek() == &Tok::Newline {
            self.take();
        }
        Ok(st)
    }

    fn parse_simple_stmt(&mut self) -> Result<Stmt, String> {
        let ln = self.line();
        if self.eat_name("return") {
            if matches!(self.peek(), Tok::Newline | Tok::Dedent | Tok::End) {
                return Ok(Stmt::Return(Expr::None(ln), ln));
            }
            return Ok(Stmt::Return(self.parse_expr()?, ln));
        }
        if self.eat_name("pass") {
            return Ok(Stmt::Expr(Expr::None(ln), ln));
        }
        // Check assignment / unpack assignment / augmented assignment
        if let Tok::Name(first) = self.peek().clone()
            && let Some(Tok::Sym(op)) = self.peek_n(1).cloned()
        {
            if op == "=" {
                self.pos += 2;
                let rhs = self.parse_expr()?;
                return Ok(Stmt::Assign(vec![first], rhs, ln));
            }
            if matches!(op.as_str(), "+=" | "-=" | "*=" | "/=") {
                self.pos += 2;
                let rhs = self.parse_expr()?;
                return Ok(Stmt::AugAssign(first, op[..1].to_owned(), rhs, ln));
            }
            if op == "," {
                let save = self.pos;
                let mut names = vec![first];
                self.pos += 1;
                let mut ok_unpack = true;
                while self.sym(",") {
                    if let Tok::Name(n) = self.peek().clone() {
                        names.push(n);
                        self.pos += 1;
                    } else {
                        ok_unpack = false;
                        break;
                    }
                }
                if ok_unpack && self.sym("=") {
                    let rhs = self.parse_expr()?;
                    return Ok(Stmt::Assign(names, rhs, ln));
                }
                self.pos = save;
            }
        }
        let e = self.parse_expr()?;
        Ok(Stmt::Expr(e, ln))
    }

    fn parse_call_args(&mut self) -> Result<(Vec<Expr>, KeywordArgs), String> {
        let mut args = Vec::new();
        let mut kwargs = Vec::new();
        if self.sym(")") {
            return Ok((args, kwargs));
        }
        loop {
            if let Tok::Name(name) = self.peek().clone()
                && self.peek_n(1) == Some(&Tok::Sym("=".into()))
            {
                self.pos += 2;
                kwargs.push((name, self.parse_expr()?));
            } else {
                args.push(self.parse_expr()?);
            }
            if self.sym(")") {
                break;
            }
            self.expect_sym(",")?;
            if self.sym(")") {
                break;
            }
        }
        Ok((args, kwargs))
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        let mut e = self.parse_prec(1)?;
        // Optional Python ternary: `a if cond else b`
        if self.eat_name("if") {
            let ln = self.line();
            let cond = self.parse_prec(1)?;
            if !self.eat_name("else") {
                return Err(format!(
                    "line {ln}: expected 'else' in conditional expression"
                ));
            }
            let alt = self.parse_expr()?;
            e = Expr::Ternary(Box::new(cond), Box::new(e), Box::new(alt), ln);
        }
        // Top-level bare comma tuple inside expressions where appropriate? Only inside ()/[] handled there.
        Ok(e)
    }

    fn parse_prec(&mut self, min_prec: u8) -> Result<Expr, String> {
        if self.nest >= MAX_NEST {
            return Err(format!(
                "line {}: expression nested deeper than {MAX_NEST}",
                self.line()
            ));
        }
        self.nest += 1;
        let expr = self.parse_operators(min_prec);
        self.nest -= 1;
        expr
    }

    fn parse_operators(&mut self, min_prec: u8) -> Result<Expr, String> {
        let ln = self.line();
        let mut lhs = match self.take() {
            Tok::Num(n) => Expr::Num(n, ln),
            Tok::Str(s) => Expr::Str(s, ln),
            Tok::Sym(s) if s == "-" || s == "+" => {
                // As in Python, `**` binds tighter than a sign on its left: -x**2 is -(x**2).
                Expr::Unary(s, Box::new(self.parse_prec(8)?), ln)
            }
            Tok::Sym(s) if s == "{" => {
                let mut pairs = Vec::new();
                if !self.sym("}") {
                    loop {
                        let k = self.parse_expr()?;
                        self.expect_sym(":")?;
                        let v = self.parse_expr()?;
                        pairs.push((k, v));
                        if self.sym("}") {
                            break;
                        }
                        self.expect_sym(",")?;
                        if self.sym("}") {
                            break;
                        }
                    }
                }
                Expr::Dict(pairs, ln)
            }
            Tok::Sym(s) if s == "(" || s == "[" => {
                let end = if s == "(" { ")" } else { "]" };
                if self.sym(end) {
                    Expr::List(Vec::new(), ln)
                } else {
                    let first_splat = self.sym("*");
                    let first_raw = self.parse_expr()?;
                    let first = if first_splat {
                        Expr::Splat(Box::new(first_raw), ln)
                    } else {
                        first_raw
                    };
                    if !first_splat && s == "[" && self.eat_name("for") {
                        let vars = self.parse_target_names()?;
                        if !self.eat_name("in") {
                            return Err(format!("line {}: expected 'in'", self.line()));
                        }
                        // Parse iterable without consuming `if` filter as ternary!
                        let iter = self.parse_prec(1)?;
                        let cond = if self.eat_name("if") {
                            Some(Box::new(self.parse_prec(1)?))
                        } else {
                            None
                        };
                        self.expect_sym("]")?;
                        Expr::ListComp {
                            item: Box::new(first),
                            vars,
                            iter: Box::new(iter),
                            cond,
                            line: ln,
                        }
                    } else if self.sym(",") {
                        let mut a = vec![first];
                        while !self.sym(end) {
                            let sp = self.sym("*");
                            let item_e = self.parse_expr()?;
                            a.push(if sp {
                                Expr::Splat(Box::new(item_e), self.line())
                            } else {
                                item_e
                            });
                            if !self.sym(",") {
                                self.expect_sym(end)?;
                                break;
                            }
                        }
                        Expr::List(a, ln)
                    } else {
                        self.expect_sym(end)?;
                        if s == "[" || first_splat {
                            Expr::List(vec![first], ln)
                        } else {
                            first
                        }
                    }
                }
            }
            Tok::Name(name) => match name.as_str() {
                "True" | "true" => Expr::Bool(true, ln),
                "False" | "false" => Expr::Bool(false, ln),
                "None" | "null" => Expr::None(ln),
                "not" => Expr::Unary("not".into(), Box::new(self.parse_prec(3)?), ln),
                _ => {
                    if self.sym("(") {
                        let (a, k) = self.parse_call_args()?;
                        Expr::Call(name, a, k, ln)
                    } else {
                        Expr::Var(name, ln)
                    }
                }
            },
            t => return Err(format!("line {ln}: expected expression, got {t:?}")),
        };

        let mut chain = 0;
        loop {
            let opln = self.line();
            chain += 1;
            if chain > MAX_CHAIN {
                return Err(format!(
                    "line {opln}: expression longer than {MAX_CHAIN} operators"
                ));
            }
            if self.sym(".") {
                let attr = self.expect_name()?;
                lhs = Expr::Attr(Box::new(lhs), attr, opln);
                continue;
            }
            if self.sym("[") {
                let idx = self.parse_expr()?;
                self.expect_sym("]")?;
                lhs = Expr::Index(Box::new(lhs), Box::new(idx), opln);
                continue;
            }
            let op = match self.peek() {
                Tok::Sym(s) | Tok::Name(s) => s.clone(),
                _ => break,
            };
            let prec = match op.as_str() {
                "|" => 1,
                "or" => 2,
                "and" => 3,
                "==" | "!=" | "<" | "<=" | ">" | ">=" => 4,
                "&" => 5,
                "+" | "-" => 6,
                "*" | "/" | "//" | "%" => 7,
                "**" => 8,
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            self.take();
            if op == "|" {
                let fname = self.expect_name()?;
                let (a, k) = if self.sym("(") {
                    self.parse_call_args()?
                } else {
                    (Vec::new(), Vec::new())
                };
                lhs = Expr::Pipe(Box::new(lhs), fname, a, k, opln);
                continue;
            }
            let rhs = self.parse_prec(if op == "**" { prec } else { prec + 1 })?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs), opln);
        }
        Ok(lhs)
    }
}

fn number(v: &Value) -> Result<f64, String> {
    match v {
        Value::Num(n) => Ok(*n),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => {
            for (suffix, factor) in [("mm", 0.001), ("cm", 0.01), ("m", 1.0)] {
                if let Some(n) = s.strip_suffix(suffix) {
                    return n
                        .trim()
                        .parse::<f64>()
                        .map(|x| x * factor)
                        .map_err(|_| format!("invalid length {s:?}"));
                }
            }
            Err(format!("expected a number or length, got {s:?}"))
        }
        _ => Err("expected a number".into()),
    }
}

fn vec2(v: &Value) -> Result<[f64; 2], String> {
    match v {
        Value::List(a) if a.len() == 2 => Ok([number(&a[0])?, number(&a[1])?]),
        _ => Err("expected a 2D point (x, y)".into()),
    }
}

fn vec3(v: &Value) -> Result<V, String> {
    match v {
        Value::List(a) if a.len() == 3 => Ok(V(number(&a[0])?, number(&a[1])?, number(&a[2])?)),
        _ => Err("expected a 3D point (x, y, z)".into()),
    }
}

fn poly2d_list(v: &Value) -> Result<Vec<[f64; 2]>, String> {
    match v {
        Value::List(items) => items.iter().map(vec2).collect(),
        _ => Err("expected a list of 2D points [(x, y), ...]".into()),
    }
}

fn path3d_list(v: &Value) -> Result<Vec<V>, String> {
    match v {
        Value::List(items) => items.iter().map(vec3).collect(),
        _ => Err("expected a list of 3D points [(x, y, z), ...]".into()),
    }
}

fn list3(v: V) -> Value {
    Value::List(vec![Value::Num(v.0), Value::Num(v.1), Value::Num(v.2)])
}

fn string(v: &Value) -> Result<&str, String> {
    match v {
        Value::Str(s) => Ok(s),
        _ => Err("expected a string".into()),
    }
}

fn mesh(v: &Value) -> Result<MeshValue, String> {
    match v {
        Value::Mesh(m) => Ok(m.clone()),
        _ => Err("expected a mesh".into()),
    }
}

fn truth(v: &Value) -> bool {
    match v {
        Value::None => false,
        Value::Bool(b) => *b,
        Value::Num(n) => *n != 0.0,
        Value::Str(s) => !s.is_empty(),
        Value::List(a) => !a.is_empty(),
        Value::Dict(d) => !d.is_empty(),
        Value::Mesh(_) => true,
    }
}

/// Smooths a 3D polyline with Catmull-Rom subdivision (`subdiv` samples per segment).
fn smooth_catmull_rom(pts: &[V], subdiv: usize) -> Vec<V> {
    if pts.len() < 3 || subdiv <= 1 {
        return pts.to_vec();
    }
    let n = pts.len();
    let mut out = Vec::with_capacity((n - 1) * subdiv + 1);
    for i in 0..n - 1 {
        let p0 = if i == 0 {
            pts[0] * 2.0 - pts[1]
        } else {
            pts[i - 1]
        };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 >= n {
            pts[n - 1] * 2.0 - pts[n - 2]
        } else {
            pts[i + 2]
        };
        for s in 0..subdiv {
            let t = s as f64 / subdiv as f64;
            let t2 = t * t;
            let t3 = t2 * t;
            let q = (p1 * 2.0
                + (p2 - p0) * t
                + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
                + (-p0 + p1 * 3.0 - p2 * 3.0 + p3) * t3)
                * 0.5;
            out.push(q);
        }
    }
    out.push(pts[n - 1]);
    out
}

/// Resamples a closed 2D polygon to `target_n` CCW vertices uniformly by perimeter arc-length.
fn resample_closed_poly2d(poly: &[[f64; 2]], target_n: usize) -> Vec<[f64; 2]> {
    if poly.is_empty() {
        return Vec::new();
    }
    if poly.len() == 1 {
        return vec![poly[0]; target_n];
    }
    // Ensure consistent CCW winding (`signed_area >= 0`) so lofted rings never invert!
    let mut clean = poly.to_vec();
    let area2: f64 = (0..clean.len())
        .map(|i| {
            let a = clean[i];
            let b = clean[(i + 1) % clean.len()];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if area2 < -1e-14 {
        clean.reverse();
    }
    if clean.len() == target_n {
        return clean;
    }
    let m = clean.len();
    let mut cum = Vec::with_capacity(m + 1);
    cum.push(0.0);
    for i in 0..m {
        let a = clean[i];
        let b = clean[(i + 1) % m];
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        cum.push(cum[i] + d);
    }
    let total = *cum.last().unwrap();
    if total <= 1e-12 {
        return vec![clean[0]; target_n];
    }
    let mut out = Vec::with_capacity(target_n);
    let mut seg = 0usize;
    for k in 0..target_n {
        let s = total * (k as f64 / target_n as f64);
        while seg + 1 < m && cum[seg + 1] < s {
            seg += 1;
        }
        let seg_len = (cum[seg + 1] - cum[seg]).max(1e-15);
        let t = ((s - cum[seg]) / seg_len).clamp(0.0, 1.0);
        let a = clean[seg];
        let b = clean[(seg + 1) % m];
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Cyclically shifts `cur` so its vertices align with `prev` with minimum squared distance (zero twist).
fn align_loft_ring(prev: &[[f64; 2]], cur: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let n = cur.len();
    if n <= 1 || prev.len() != n {
        return cur.to_vec();
    }
    // Use normalized directions relative to centroid so differently scaled sections still align by angle!
    let center = |pts: &[[f64; 2]]| -> [f64; 2] {
        let (sx, sy) = pts
            .iter()
            .fold((0.0, 0.0), |(ax, ay), p| (ax + p[0], ay + p[1]));
        [sx / n as f64, sy / n as f64]
    };
    let cp = center(prev);
    let cc = center(cur);
    let norm_dirs = |pts: &[[f64; 2]], c: [f64; 2]| -> Vec<[f64; 2]> {
        let r_max = pts
            .iter()
            .map(|p| (p[0] - c[0]).hypot(p[1] - c[1]))
            .fold(0.0_f64, f64::max);
        if r_max <= 1e-12 {
            vec![[0.0, 0.0]; n]
        } else {
            pts.iter()
                .map(|p| [(p[0] - c[0]) / r_max, (p[1] - c[1]) / r_max])
                .collect()
        }
    };
    let dp = norm_dirs(prev, cp);
    let dc = norm_dirs(cur, cc);
    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..n {
        let cost: f64 = (0..n)
            .map(|i| {
                let a = dp[i];
                let b = dc[(i + shift) % n];
                let dx = a[0] - b[0];
                let dy = a[1] - b[1];
                dx * dx + dy * dy
            })
            .sum();
        if cost < best_cost - 1e-12 {
            best_cost = cost;
            best_shift = shift;
        }
    }
    (0..n).map(|i| cur[(i + best_shift) % n]).collect()
}

/// Analytic watertight tapered capsule between 3D endpoints `a` and `b` with radii `ra` and `rb`.
fn build_capsule_mesh(a: V, b: V, ra: f64, rb: f64, segs: usize) -> Result<RawMesh, String> {
    let ra = ra.max(1e-5);
    let rb = rb.max(1e-5);
    let segs = segs.max(6);
    super::build::check_grid(segs.saturating_add(1), (segs / 2).saturating_add(8))?;
    let len = (b - a).len();
    if len <= 1e-7 {
        return build_analytic_shape(&ShapeSpec::Sphere {
            r: ra.max(rb),
            scale: [1.0, 1.0, 1.0],
            segs,
            rings: (segs / 2).max(6),
        })
        .map_err(|e| e.to_string());
    }
    let hemi_rings = (segs / 4).max(3);
    let mut profile = Vec::with_capacity(hemi_rings * 2 + 2);
    // Radius = R * sin(angle from the pole), so both poles are exactly r = 0 and `revolve` closes them
    // with an apex (`R * cos(pi/2)` ~ 1e-18 made a micro-ring + flat cap that welds non-manifold).
    let polar = |i: usize| (PI * 0.5) * (i as f64 / hemi_rings as f64);
    // Bottom hemisphere centered at y = 0, pole -> equator
    for i in 0..=hemi_rings {
        profile.push([ra * polar(i).sin(), -ra * polar(i).cos()]);
    }
    // Top hemisphere centered at y = len, equator -> pole
    for i in (0..=hemi_rings).rev() {
        profile.push([rb * polar(i).sin(), len + rb * polar(i).cos()]);
    }
    let mut raw = build_analytic_shape(&ShapeSpec::Revolve {
        profile,
        axis: Dir::Up,
        segs,
        angle_deg: 360.0,
        scale: [1.0, 1.0, 1.0],
    })
    .map_err(|e| e.to_string())?;
    let dir = (b - a) * (1.0 / len);
    let q = Q::arc(V::Y, dir);
    for p in &mut raw.pos {
        *p = a + q.rot(*p);
    }
    for n in &mut raw.nrm {
        *n = q.rot(*n);
    }
    Ok(raw)
}

/// Smooth continuous watertight variable-radius capsule chain along `[(V, r), ...]` with hemispherical end-caps.
fn build_capsule_chain_mesh(
    nodes: &[(V, f64)],
    segs: usize,
    subdiv: usize,
) -> Result<RawMesh, String> {
    if nodes.is_empty() {
        return Err("capsule_chain needs at least 1 point".into());
    }
    if nodes.len() == 1 {
        super::build::check_grid(segs.saturating_add(1), (segs / 2).saturating_add(8))?;
        return build_analytic_shape(&ShapeSpec::Sphere {
            r: nodes[0].1.max(1e-4),
            scale: [1.0, 1.0, 1.0],
            segs: segs.max(6),
            rings: (segs / 2).max(4),
        })
        .map_err(|e| e.to_string());
    }
    if nodes.len() == 2 {
        return build_capsule_mesh(nodes[0].0, nodes[1].0, nodes[0].1, nodes[1].1, segs);
    }
    let m = segs.max(6);
    let sub = subdiv.max(1);
    let n_ctrl = nodes.len();
    let rows = (n_ctrl - 1).saturating_mul(sub).saturating_add(m);
    super::build::check_grid(m.saturating_add(1), rows)?;
    let mut spine = Vec::with_capacity((n_ctrl - 1) * sub + 1);
    let mut radii = Vec::with_capacity((n_ctrl - 1) * sub + 1);
    for i in 0..n_ctrl - 1 {
        let (p0, r0) = if i == 0 {
            (nodes[0].0 * 2.0 - nodes[1].0, nodes[0].1)
        } else {
            nodes[i - 1]
        };
        let (p1, r1) = nodes[i];
        let (p2, r2) = nodes[i + 1];
        let (p3, r3) = if i + 2 >= n_ctrl {
            (
                nodes[n_ctrl - 1].0 * 2.0 - nodes[n_ctrl - 2].0,
                nodes[n_ctrl - 1].1,
            )
        } else {
            nodes[i + 2]
        };
        for s in 0..sub {
            let t = s as f64 / sub as f64;
            let t2 = t * t;
            let t3 = t2 * t;
            let q = (p1 * 2.0
                + (p2 - p0) * t
                + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
                + (-p0 + p1 * 3.0 - p2 * 3.0 + p3) * t3)
                * 0.5;
            let qr = (2.0 * r1
                + (r2 - r0) * t
                + (2.0 * r0 - 5.0 * r1 + 4.0 * r2 - r3) * t2
                + (-r0 + 3.0 * r1 - 3.0 * r2 + r3) * t3)
                * 0.5;
            if spine.last().is_none_or(|prev: &V| (*prev - q).len() > 1e-7) {
                spine.push(q);
                radii.push(qr.max(1e-4));
            }
        }
    }
    let last = nodes[n_ctrl - 1];
    if spine
        .last()
        .is_none_or(|prev| (*prev - last.0).len() > 1e-7)
    {
        spine.push(last.0);
        radii.push(last.1.max(1e-4));
    }
    if spine.len() < 2 {
        return build_capsule_mesh(nodes[0].0, last.0, nodes[0].1, last.1, m);
    }

    let k = spine.len();
    let mut tangents = Vec::with_capacity(k);
    for i in 0..k {
        let d = if i == 0 {
            spine[1] - spine[0]
        } else if i + 1 == k {
            spine[k - 1] - spine[k - 2]
        } else {
            (spine[i + 1] - spine[i - 1]) * 0.5
        };
        tangents.push(if d.len() > 1e-12 { d.unit() } else { V::Y });
    }
    let mut normals = Vec::with_capacity(k);
    normals.push(tangents[0].perp());
    for i in 1..k {
        let carried = Q::arc(tangents[i - 1], tangents[i]).rot(normals[i - 1]);
        let orth = carried - tangents[i] * carried.dot(tangents[i]);
        normals.push(if orth.len() > 1e-12 {
            orth.unit()
        } else {
            tangents[i].perp()
        });
    }
    // Right-handed ring frame (b = t x n) so every quad and the accumulated vertex normals face outward.
    let binormals: Vec<V> = (0..k).map(|i| tangents[i].cross(normals[i])).collect();

    // Build profile rings: start hemi rings + spine rings + end hemi rings, bounded by start_pole and end_pole!
    let cap_steps = (m / 4).max(3);
    let mut rings: Vec<Vec<V>> = Vec::with_capacity(k + 2 * (cap_steps - 1));
    let r_start = radii[0];
    for step in (1..cap_steps).rev() {
        let ang = (PI * 0.5) * (step as f64 / cap_steps as f64);
        let c = spine[0] - tangents[0] * (r_start * ang.sin());
        let rr = r_start * ang.cos();
        rings.push(
            (0..m)
                .map(|j| {
                    let ph = TAU * j as f64 / m as f64;
                    c + (normals[0] * ph.cos() + binormals[0] * ph.sin()) * rr
                })
                .collect(),
        );
    }
    for i in 0..k {
        rings.push(
            (0..m)
                .map(|j| {
                    let ph = TAU * j as f64 / m as f64;
                    spine[i] + (normals[i] * ph.cos() + binormals[i] * ph.sin()) * radii[i]
                })
                .collect(),
        );
    }
    let r_end = radii[k - 1];
    for step in 1..cap_steps {
        let ang = (PI * 0.5) * (step as f64 / cap_steps as f64);
        let c = spine[k - 1] + tangents[k - 1] * (r_end * ang.sin());
        let rr = r_end * ang.cos();
        rings.push(
            (0..m)
                .map(|j| {
                    let ph = TAU * j as f64 / m as f64;
                    c + (normals[k - 1] * ph.cos() + binormals[k - 1] * ph.sin()) * rr
                })
                .collect(),
        );
    }
    let start_pole = spine[0] - tangents[0] * r_start;
    let end_pole = spine[k - 1] + tangents[k - 1] * r_end;

    // Emit watertight mesh with seam UV column `(m + 1)` and smooth area-weighted normals.
    let nr = rings.len();
    let cols = m + 1;
    let mut raw = RawMesh::default();
    let mut ring_acc = vec![V::default(); nr * m];
    let mut start_n = -tangents[0];
    let mut end_n = tangents[k - 1];
    for j in 0..m {
        let j1 = (j + 1) % m;
        let fn0 = (rings[0][j1] - start_pole).cross(rings[0][j] - start_pole);
        start_n = start_n + fn0;
        ring_acc[j] = ring_acc[j] + fn0;
        ring_acc[j1] = ring_acc[j1] + fn0;
        let fn1 = (rings[nr - 1][j] - end_pole).cross(rings[nr - 1][j1] - end_pole);
        end_n = end_n + fn1;
        ring_acc[(nr - 1) * m + j] = ring_acc[(nr - 1) * m + j] + fn1;
        ring_acc[(nr - 1) * m + j1] = ring_acc[(nr - 1) * m + j1] + fn1;
    }
    for i in 0..nr - 1 {
        for j in 0..m {
            let j1 = (j + 1) % m;
            let (a, b, c, d) = (rings[i][j], rings[i][j1], rings[i + 1][j1], rings[i + 1][j]);
            let n1 = (b - a).cross(c - a);
            let n2 = (c - a).cross(d - a);
            ring_acc[i * m + j] = ring_acc[i * m + j] + n1 + n2;
            ring_acc[i * m + j1] = ring_acc[i * m + j1] + n1;
            ring_acc[(i + 1) * m + j1] = ring_acc[(i + 1) * m + j1] + n1 + n2;
            ring_acc[(i + 1) * m + j] = ring_acc[(i + 1) * m + j] + n2;
        }
    }
    for i in 0..nr {
        let v = (i + 1) as f32 / (nr + 1) as f32;
        for j in 0..cols {
            let jm = j % m;
            raw.pos.push(rings[i][jm]);
            let nv = ring_acc[i * m + jm];
            raw.nrm
                .push(if nv.len() > 1e-15 { nv.unit() } else { V::Y });
            raw.uv.push([j as f32 / m as f32, v]);
        }
    }
    for i in 0..nr - 1 {
        let r0 = (i * cols) as u32;
        let r1 = ((i + 1) * cols) as u32;
        for j in 0..m as u32 {
            raw.tris.push([r0 + j, r0 + j + 1, r1 + j + 1]);
            raw.tris.push([r0 + j, r1 + j + 1, r1 + j]);
        }
    }
    let sn = if start_n.len() > 1e-15 {
        start_n.unit()
    } else {
        -tangents[0]
    };
    for j in 0..m as u32 {
        let pid = raw.pos.len() as u32;
        raw.pos.push(start_pole);
        raw.nrm.push(sn);
        raw.uv.push([(j as f32 + 0.5) / m as f32, 0.0]);
        raw.tris.push([pid, j + 1, j]);
    }
    let en = if end_n.len() > 1e-15 {
        end_n.unit()
    } else {
        tangents[k - 1]
    };
    let last_row = ((nr - 1) * cols) as u32;
    for j in 0..m as u32 {
        let pid = raw.pos.len() as u32;
        raw.pos.push(end_pole);
        raw.nrm.push(en);
        raw.uv.push([(j as f32 + 0.5) / m as f32, 1.0]);
        raw.tris.push([pid, last_row + j, last_row + j + 1]);
    }
    Ok(raw)
}

/// Fast local narrow-band SDF smooth union `smin(da, db, blend_r)` between two closed meshes.
fn build_smooth_blend_mesh(
    a: &RawMesh,
    b: &RawMesh,
    blend_r: f64,
    voxel_opt: Option<f64>,
) -> Result<RawMesh, String> {
    if a.is_empty() {
        return Ok(b.clone());
    }
    if b.is_empty() {
        return Ok(a.clone());
    }
    let bb_a = a.aabb().unwrap();
    let bb_b = b.aabb().unwrap();
    let k = blend_r.max(1e-4);
    let mut bb = bb_a.union(bb_b);
    let diag = bb.size().len().max(0.02);
    let voxel = voxel_opt.unwrap_or((diag / 52.0).max(0.0025).min(diag / 16.0));
    let pad = k + voxel * 2.5;
    bb.min = bb.min - V(pad, pad, pad);
    bb.max = bb.max + V(pad, pad, pad);
    let size = bb.size();
    let (dims, count) = super::build::sdf::grid_dims(size, voxel)?;
    let [nx, ny, _] = dims;

    let ta: Vec<[usize; 3]> = a
        .tris
        .iter()
        .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
        .collect();
    let tb: Vec<[usize; 3]> = b
        .tris
        .iter()
        .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
        .collect();
    let bvh_a = crate::mesh_bvh::FlatBvh::build(&a.pos, &ta);
    let bvh_b = crate::mesh_bvh::FlatBvh::build(&b.pos, &tb);

    let mut phi = vec![(voxel * 4.0) as f32; count];
    let skip = voxel * 3.5;
    crate::parallel::rows(&mut phi, nx, |row, values| {
        let iy = row % ny;
        let iz = row / ny;
        let py = bb.min.1 + iy as f64 * voxel;
        let pz = bb.min.2 + iz as f64 * voxel;
        let mut ix = 0usize;
        while ix < nx {
            let p = V(bb.min.0 + ix as f64 * voxel, py, pz);
            let (da_u, qa, na) = bvh_a.nearest_surface(p, &a.pos, &ta);
            let in_a = if da_u < voxel * 1.5 {
                bvh_a.contains_point(p, &a.pos, &ta)
            } else {
                (p - qa).dot(na) < 0.0
            };
            let da = if in_a { -da_u } else { da_u };

            let (db_u, qb, nb) = bvh_b.nearest_surface(p, &b.pos, &tb);
            let in_b = if db_u < voxel * 1.5 {
                bvh_b.contains_point(p, &b.pos, &tb)
            } else {
                (p - qb).dot(nb) < 0.0
            };
            let db = if in_b { -db_u } else { db_u };

            let h = (0.5 + 0.5 * (db - da) / k).clamp(0.0, 1.0);
            let d = (db * (1.0 - h) + da * h - k * h * (1.0 - h)) as f32;
            values[ix] = d;
            if (d as f64).abs() > skip && ix + 2 < nx {
                values[ix + 1] = d;
                ix += 2;
            } else {
                ix += 1;
            }
        }
    });

    let tm = crate::mesh_polish::extract_surface_nets_f32(bb.min, voxel, dims, &phi, 2);
    let h_span = size.1.max(voxel);
    let mut nrm = vec![V::default(); tm.pos.len()];
    for &[i0, i1, i2] in &tm.tris {
        let fnrm = (tm.pos[i1] - tm.pos[i0]).cross(tm.pos[i2] - tm.pos[i0]);
        nrm[i0] = nrm[i0] + fnrm;
        nrm[i1] = nrm[i1] + fnrm;
        nrm[i2] = nrm[i2] + fnrm;
    }
    for n in &mut nrm {
        *n = if n.len() > 1e-15 { n.unit() } else { V::Y };
    }
    let uv = tm
        .pos
        .iter()
        .map(|p| {
            [
                ((p.0.atan2(p.2) / TAU + 0.5).clamp(0.0, 1.0)) as f32,
                ((p.1 - bb.min.1) / h_span).clamp(0.0, 1.0) as f32,
            ]
        })
        .collect();
    Ok(RawMesh {
        pos: tm.pos,
        nrm,
        uv,
        tris: tm
            .tris
            .into_iter()
            .map(|t| [t[0] as u32, t[1] as u32, t[2] as u32])
            .collect(),
    })
}

/// Rotates a partial-sector Y-axis mesh (`0..arc_deg` where `0 = +X, 90 = +Z`) so its center faces `facing` or `center_deg`.
fn orient_partial_sector_xz(
    raw: &mut RawMesh,
    arc_deg: f64,
    start_deg: Option<f64>,
    center_deg: Option<f64>,
    facing: Option<&str>,
) -> Result<(), String> {
    if arc_deg.abs() >= 359.999 && start_deg.is_none() && center_deg.is_none() && facing.is_none() {
        return Ok(());
    }
    let delta_rad = if let Some(s) = start_deg {
        s.to_radians()
    } else {
        // Default partial arcs face `+Z` front (`target_th = +PI/2`)!
        let target_th = if let Some(c) = center_deg {
            PI * 0.5 - c.to_radians()
        } else {
            match facing.unwrap_or("front") {
                "front" | "+z" | "+Z" => PI * 0.5,
                "back" | "-z" | "-Z" => -PI * 0.5,
                "left" | "+x" | "+X" => 0.0,
                "right" | "-x" | "-X" => PI,
                other => {
                    return Err(format!(
                        "facing must be 'front', 'back', 'left', or 'right' (got {other:?})"
                    ));
                }
            }
        };
        target_th - 0.5 * arc_deg.to_radians()
    };
    if delta_rad.abs() < 1e-12 {
        return Ok(());
    }
    let (s, c) = delta_rad.sin_cos();
    for p in &mut raw.pos {
        let (x, z) = (p.0, p.2);
        p.0 = x * c - z * s;
        p.2 = x * s + z * c;
    }
    for n in &mut raw.nrm {
        let (x, z) = (n.0, n.2);
        n.0 = x * c - z * s;
        n.2 = x * s + z * c;
    }
    Ok(())
}

struct Surface {
    points: Vec<V>,
    faces: Vec<[usize; 3]>,
    bvh: crate::mesh_bvh::FlatBvh,
}

impl Surface {
    fn load(path: &std::path::Path) -> R<Self> {
        let model = crate::model::Model::load(path)?;
        let world = model.world(&model.rest);
        let mut points = Vec::new();
        let mut faces = Vec::new();
        for mesh in &model.meshes {
            let base = points.len();
            points.extend(mesh.skin(&world));
            faces.extend(mesh.triangles.iter().map(|t| t.map(|i| base + i)));
        }
        if faces.is_empty() {
            return crate::fail("--surface has no triangles");
        }
        let bvh = crate::mesh_bvh::FlatBvh::build(&points, &faces);
        Ok(Self { points, faces, bvh })
    }
}

struct Env {
    equalize_uv_density: bool,
    surface: Option<Surface>,
    globals: BTreeMap<String, Value>,
    var_order: Vec<String>,
    explicit_parts: Vec<(String, MeshValue)>,
    funcs: BTreeMap<String, UserFn>,
    materials: BTreeMap<String, ResolvedMaterial>,
    pivot: Option<V>,
    landmarks: BTreeMap<String, V>,
    calls: usize,
    /// Closest known name for the error being returned.
    did_you_mean: Option<String>,
}

/// Every built-in function and the keyword arguments it reads. `call` rejects any other keyword,
/// so add new ones here.
#[rustfmt::skip]
const BUILTINS: &[(&[&str], &[&str])] = &[
    (&["rock"], &["seed", "style"]),
    (&["grain_uv", "bark_uv"], &["seed"]),
    (&["box"], &["w", "h", "d", "bevel", "segs", "size"]),
    (&["sphere"], &["scale", "r", "segs", "rings"]),
    (&["cyl"], &["r", "h", "segs", "axis", "r_top", "r2"]),
    (&["cone"], &["r_bottom", "h", "segs", "axis", "r", "r_top", "r2"]),
    (&["capsule"], &["a", "b", "ra", "rb", "segs", "r"]),
    (&["capsule_chain"], &["points", "segs", "smooth", "nodes"]),
    (&["torus"], &["arc_deg", "r", "tube", "segs", "tube_segs", "start_deg", "center_deg", "axis", "facing"]),
    (&["ring", "pipe"], &["r_outer", "r_inner", "h", "segs", "axis"]),
    (&["tube"], &["points", "r", "r_end", "segs", "smooth", "cap", "path", "r_start"]),
    (&["revolve", "lathe"], &["profile", "segs", "angle_deg", "scale", "start_deg", "center_deg", "axis", "facing"]),
    (&["tube_on"], &["target", "points", "r", "r_end", "sink", "segs", "smooth", "cap", "on", "path", "r_start"]),
    (&["equalize_uv_density"], &[]),
    (&["patch"], &["rows", "wrap"]),
    (&["loft"], &["sections", "closed_caps", "axis", "along"]),
    (&["sweep"], &["section", "path", "scale_end", "twist_deg", "smooth", "closed_caps", "profile"]),
    (&["extrude", "extrude2d"], &["polygon", "from_v", "to_v", "from", "to", "depth", "axis", "poly", "poly2d", "h"]),
    (&["sin", "cos", "tan", "asin", "acos", "sqrt", "abs", "rad", "deg", "floor", "ceil", "round", "int", "float"], &["x"]),
    (&["atan2"], &["y", "x"]),
    (&["min", "max"], &[]),
    (&["clamp"], &["x", "lo", "hi"]),
    (&["lerp"], &["a", "b", "t"]),
    (&["len"], &[]),
    (&["enumerate"], &["start"]),
    (&["zip"], &[]),
    (&["range"], &["end", "start", "step"]),
    (&["poly2d"], &[]),
    (&["pleated2d", "pleated_circ"], &["r", "folds", "depth", "segs", "rz"]),
    (&["circ", "circle"], &["r", "segs"]),
    (&["ellipse"], &["rx", "rz", "segs"]),
    (&["ngon"], &["r", "sides"]),
    (&["rect2d"], &["w", "d", "bevel"]),
    (&["diamond2d"], &["w", "d", "fuller", "fuller_w"]),
    (&["move", "at", "translate"], &["x", "y", "z"]),
    (&["rot"], &["rx", "ry", "rz"]),
    (&["rot_x", "rot_y", "rot_z"], &["deg"]),
    (&["aim"], &[]),
    (&["align_ymin", "align_z0", "align_ymax", "on_top_of", "below", "center_xz"], &["z", "gap", "y"]),
    (&["scale", "mirror_x", "mirror_z", "flip_x"], &["keep", "sx", "sy", "sz"]),
    (&["radial"], &["n", "r", "arc_deg", "start_deg"]),
    (&["linear_array"], &["n", "dx", "dy", "dz"]),
    (&["grid_array"], &["nx", "nz", "dx", "dz", "centered"]),
    (&["project_rows"], &["on", "y_from", "y_to", "rows", "spacing", "count", "sink", "stagger", "target", "angle_range"]),
    (&["project_along"], &["curve", "on", "count", "spacing", "sink"]),
    (&["add", "cut", "intersect"], &[]),
    (&["blend", "smooth_union"], &["other", "r", "voxel", "b"]),
    (&["snap_to", "on_surface"], &["target", "dir", "sink", "align_normal", "on"]),
    (&["_sprigs"], &[]),
    (&["union_all", "merge"], &[]),
    (&["slice"], &["normal", "point", "cap"]),
    (&["groove_ring"], &["y", "width", "depth", "profile", "axis"]),
    (&["groove_line"], &["p0", "p1", "width", "depth", "profile"]),
    (&["normals", "smooth"], &["crease_deg"]),
    (&["mat"], &["name", "color", "metallic", "roughness", "double_sided", "grain", "srgb", "bump", "grain_scale", "bump_scale", "role"]),
    (&["color"], &["color", "metallic", "roughness", "double_sided", "srgb"]),
    (&["tag"], &["deform", "parent_bone"]),
    (&["export", "part"], &["name", "mesh"]),
    (&["hide", "del"], &[]),
    (&["set_pivot"], &["x", "y", "z"]),
    (&["surface_hit"], &["origin", "dir"]),
    (&["set_landmark"], &["name", "pos"]),
    (&["set_landmarks"], &[]),
    (&["humanoid_landmarks"], &["H", "ground_y"]),
];

/// Names that other tools use for a built-in, too far apart for the spelling check.
const FOREIGN_NAMES: &[(&str, &str)] = &[
    ("cylinder", "cyl"),
    ("rotate", "rot"),
    ("cube", "box"),
    ("cuboid", "box"),
    ("union", "add"),
    ("subtract", "cut"),
    ("difference", "cut"),
    ("intersection", "intersect"),
    ("rectangle", "rect2d"),
    ("material", "mat"),
];

impl Env {
    fn unknown_function(&mut self, name: &str) -> String {
        let foreign = FOREIGN_NAMES.iter().find(|row| row.0 == name);
        self.did_you_mean = foreign.map(|row| row.1.to_owned()).or_else(|| {
            let known = BUILTINS.iter().flat_map(|row| row.0.iter().copied());
            // Names with a leading underscore serve the built-in generators.
            let known = known.filter(|n| !n.starts_with('_'));
            suggest(name, known.chain(self.funcs.keys().map(String::as_str)))
                .first()
                .map(ToString::to_string)
        });
        match &self.did_you_mean {
            Some(near) => format!("unknown function {name:?}; did you mean {near}?"),
            None => format!("unknown function {name:?}; run: formframe make-model spec"),
        }
    }

    fn check_keywords(
        &mut self,
        name: &str,
        given: &BTreeMap<String, Value>,
        known: &[&str],
    ) -> Result<(), String> {
        let Some(bad) = given.keys().find(|k| !known.contains(&k.as_str())) else {
            return Ok(());
        };
        self.did_you_mean = suggest(bad, known.iter().copied())
            .first()
            .map(ToString::to_string);
        let near = self
            .did_you_mean
            .as_ref()
            .map_or(String::new(), |n| format!("; did you mean {n}?"));
        let list = if known.is_empty() {
            "it takes no keyword arguments".to_owned()
        } else {
            format!("keywords: {}", known.join(", "))
        };
        Err(format!("{name}: unknown argument {bad:?}{near}; {list}"))
    }

    fn set_var(&mut self, scopes: &mut [BTreeMap<String, Value>], name: String, val: Value) {
        if let Some(local) = scopes.last_mut() {
            local.insert(name, val);
        } else {
            if !self.globals.contains_key(&name) {
                self.var_order.push(name.clone());
            }
            self.globals.insert(name, val);
        }
    }

    fn get_var<'a>(
        &'a self,
        scopes: &'a [BTreeMap<String, Value>],
        name: &str,
    ) -> Option<&'a Value> {
        for s in scopes.iter().rev() {
            if let Some(v) = s.get(name) {
                return Some(v);
            }
        }
        self.globals.get(name)
    }

    /// Borrows a plain variable so index and attribute reads skip cloning the whole value.
    fn var_ref<'a>(
        &'a self,
        scopes: &'a [BTreeMap<String, Value>],
        expr: &Expr,
    ) -> Option<&'a Value> {
        match expr {
            Expr::Var(name, _) if !matches!(name.as_str(), "pi" | "PI" | "tau" | "TAU") => {
                self.get_var(scopes, name)
            }
            _ => None,
        }
    }

    fn bind_target(
        &mut self,
        scopes: &mut [BTreeMap<String, Value>],
        names: &[String],
        val: Value,
    ) -> Result<(), String> {
        if names.len() == 1 {
            self.set_var(scopes, names[0].clone(), val);
            return Ok(());
        }
        match val {
            Value::List(items) if items.len() == names.len() => {
                for (n, v) in names.iter().zip(items) {
                    self.set_var(scopes, n.clone(), v);
                }
                Ok(())
            }
            _ => Err(format!(
                "cannot unpack into {} variables (value length mismatch)",
                names.len()
            )),
        }
    }

    fn exec_block(
        &mut self,
        stmts: &[Stmt],
        scopes: &mut Vec<BTreeMap<String, Value>>,
    ) -> Result<Option<Value>, String> {
        for st in stmts {
            match st {
                Stmt::Assign(names, expr, ln) => {
                    let v = self
                        .eval_expr(expr, scopes)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                    self.bind_target(scopes, names, v)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                }
                Stmt::AugAssign(name, op, expr, ln) => {
                    // A list is not copied up front: the rhs may read it, then it grows in place.
                    let cur = match self.get_var(scopes, name) {
                        None => return Err(format!("line {ln}: unknown variable {name:?}")),
                        Some(Value::List(_)) => None,
                        Some(v) => Some(v.clone()),
                    };
                    let mut rhs = self
                        .eval_expr(expr, scopes)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                    let slot = match scopes.last_mut() {
                        Some(local) => local.get_mut(name),
                        None => self.globals.get_mut(name),
                    };
                    if op == "+"
                        && let Value::List(items) = &mut rhs
                        && let Some(Value::List(list)) = slot
                    {
                        list.append(items);
                        continue;
                    }
                    let cur = match cur {
                        Some(v) => v,
                        None => self
                            .get_var(scopes, name)
                            .cloned()
                            .ok_or_else(|| format!("line {ln}: unknown variable {name:?}"))?,
                    };
                    let next = self
                        .eval_bin_op(op, cur, rhs)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                    self.set_var(scopes, name.clone(), next);
                }
                Stmt::Def(name, params, body, _) => {
                    self.funcs.insert(
                        name.clone(),
                        UserFn {
                            params: params.clone(),
                            body: body.clone(),
                        },
                    );
                }
                Stmt::For(vars, iter_expr, body, ln) => {
                    let iter_val = self
                        .eval_expr(iter_expr, scopes)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                    let Value::List(items) = iter_val else {
                        return Err(format!("line {ln}: for-loop expects a list or range"));
                    };
                    for item in items {
                        self.bind_target(scopes, vars, item)
                            .map_err(|e| Self::tag_line(*ln, e))?;
                        if let Some(ret) = self.exec_block(body, scopes)? {
                            return Ok(Some(ret));
                        }
                    }
                }
                Stmt::If(arms, else_body, ln) => {
                    let mut matched = false;
                    for (cond_expr, body) in arms {
                        let c = self
                            .eval_expr(cond_expr, scopes)
                            .map_err(|e| Self::tag_line(*ln, e))?;
                        if truth(&c) {
                            matched = true;
                            if let Some(ret) = self.exec_block(body, scopes)? {
                                return Ok(Some(ret));
                            }
                            break;
                        }
                    }
                    if !matched
                        && !else_body.is_empty()
                        && let Some(ret) = self.exec_block(else_body, scopes)?
                    {
                        return Ok(Some(ret));
                    }
                }
                Stmt::Return(expr, ln) => {
                    let v = self
                        .eval_expr(expr, scopes)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                    return Ok(Some(v));
                }
                Stmt::Expr(expr, ln) => {
                    self.eval_expr(expr, scopes)
                        .map_err(|e| Self::tag_line(*ln, e))?;
                }
            }
        }
        Ok(None)
    }

    fn tag_line(ln: usize, e: String) -> String {
        if e.starts_with("line ") {
            e
        } else {
            format!("line {ln}: {e}")
        }
    }

    fn eval_bin_op(&self, op: &str, lhs: Value, rhs: Value) -> Result<Value, String> {
        match (op, &lhs, &rhs) {
            ("+", Value::Mesh(a), Value::Mesh(b)) => {
                let mut m = a.clone();
                m.local = None;
                m.mesh = super::boolean::mesh_union(&a.mesh, &b.mesh);
                Ok(Value::Mesh(m))
            }
            ("-", Value::Mesh(a), Value::Mesh(b)) => {
                let mut m = a.clone();
                m.local = None;
                m.mesh = super::boolean::mesh_cut(&a.mesh, &b.mesh).map_err(|e| e.to_string())?;
                Ok(Value::Mesh(m))
            }
            ("&", Value::Mesh(a), Value::Mesh(b)) => {
                let mut m = a.clone();
                m.local = None;
                m.mesh =
                    super::boolean::mesh_intersect(&a.mesh, &b.mesh).map_err(|e| e.to_string())?;
                Ok(Value::Mesh(m))
            }
            ("+", Value::List(a), Value::List(b)) => {
                let mut v = a.clone();
                v.extend(b.iter().cloned());
                Ok(Value::List(v))
            }
            ("+", Value::Str(a), Value::Str(b)) => Ok(Value::Str(format!("{a}{b}"))),
            ("==", Value::Str(a), Value::Str(b)) => Ok(Value::Bool(a == b)),
            ("!=", Value::Str(a), Value::Str(b)) => Ok(Value::Bool(a != b)),
            ("==", Value::None, Value::None) => Ok(Value::Bool(true)),
            ("!=", Value::None, Value::None) => Ok(Value::Bool(false)),
            ("==", Value::None, _) | ("==", _, Value::None) => Ok(Value::Bool(false)),
            ("!=", Value::None, _) | ("!=", _, Value::None) => Ok(Value::Bool(true)),
            _ => {
                let a = number(&lhs)?;
                let b = number(&rhs)?;
                match op {
                    "+" => Ok(Value::Num(a + b)),
                    "-" => Ok(Value::Num(a - b)),
                    "*" => Ok(Value::Num(a * b)),
                    "/" if b != 0.0 => Ok(Value::Num(a / b)),
                    "//" if b != 0.0 => Ok(Value::Num((a / b).floor())),
                    "%" if b != 0.0 => Ok(Value::Num(a.rem_euclid(b))),
                    "**" => Ok(Value::Num(a.powf(b))),
                    "==" => Ok(Value::Bool((a - b).abs() <= 1e-12)),
                    "!=" => Ok(Value::Bool((a - b).abs() > 1e-12)),
                    "<" => Ok(Value::Bool(a < b)),
                    "<=" => Ok(Value::Bool(a <= b)),
                    ">" => Ok(Value::Bool(a > b)),
                    ">=" => Ok(Value::Bool(a >= b)),
                    _ => Err(format!("invalid operation '{op}' (or division by zero)")),
                }
            }
        }
    }

    fn eval_expr(
        &mut self,
        expr: &Expr,
        scopes: &mut Vec<BTreeMap<String, Value>>,
    ) -> Result<Value, String> {
        match expr {
            Expr::None(_) => Ok(Value::None),
            Expr::Bool(b, _) => Ok(Value::Bool(*b)),
            Expr::Num(n, _) => Ok(Value::Num(*n)),
            Expr::Str(s, _) => Ok(Value::Str(s.clone())),
            Expr::Var(name, ln) => match name.as_str() {
                "pi" | "PI" => Ok(Value::Num(PI)),
                "tau" | "TAU" => Ok(Value::Num(TAU)),
                _ => self
                    .get_var(scopes, name)
                    .cloned()
                    .ok_or_else(|| format!("line {ln}: unknown variable {name:?}")),
            },
            Expr::Splat(_inner, ln) => Err(format!(
                "line {ln}: '*' unpack is only valid inside [...] or (...)"
            )),
            Expr::List(items, _) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    if let Expr::Splat(inner, ln) = it {
                        match self.eval_expr(inner, scopes)? {
                            Value::List(sub) => out.extend(sub),
                            _ => return Err(format!("line {ln}: '*' unpack requires a list")),
                        }
                    } else {
                        out.push(self.eval_expr(it, scopes)?);
                    }
                }
                Ok(Value::List(out))
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                line,
            } => {
                let iter_val = self
                    .eval_expr(iter, scopes)
                    .map_err(|e| Self::tag_line(*line, e))?;
                let Value::List(src) = iter_val else {
                    return Err(format!("line {line}: list comprehension expects a list"));
                };
                scopes.push(BTreeMap::new());
                let mut out = Vec::with_capacity(src.len());
                for elem in src {
                    if let Err(e) = self.bind_target(scopes, vars, elem) {
                        scopes.pop();
                        return Err(Self::tag_line(*line, e));
                    }
                    if let Some(c) = cond {
                        let cv = match self.eval_expr(c, scopes) {
                            Ok(v) => v,
                            Err(e) => {
                                scopes.pop();
                                return Err(Self::tag_line(*line, e));
                            }
                        };
                        if !truth(&cv) {
                            continue;
                        }
                    }
                    match self.eval_expr(item, scopes) {
                        Ok(v) => out.push(v),
                        Err(e) => {
                            scopes.pop();
                            return Err(Self::tag_line(*line, e));
                        }
                    }
                }
                scopes.pop();
                Ok(Value::List(out))
            }
            Expr::Dict(pairs, _) => {
                let mut d = BTreeMap::new();
                for (ke, ve) in pairs {
                    let kv = self.eval_expr(ke, scopes)?;
                    let k = string(&kv)?.to_owned();
                    let vv = self.eval_expr(ve, scopes)?;
                    d.insert(k, vv);
                }
                Ok(Value::Dict(d))
            }
            Expr::Unary(op, inner, ln) => {
                let v = self
                    .eval_expr(inner, scopes)
                    .map_err(|e| Self::tag_line(*ln, e))?;
                match op.as_str() {
                    "not" => Ok(Value::Bool(!truth(&v))),
                    "-" => Ok(Value::Num(-number(&v).map_err(|e| Self::tag_line(*ln, e))?)),
                    "+" => Ok(Value::Num(number(&v).map_err(|e| Self::tag_line(*ln, e))?)),
                    _ => Err(format!("line {ln}: unknown unary '{op}'")),
                }
            }
            Expr::Binary(op, l, r, ln) => {
                if op == "and" {
                    let lv = self.eval_expr(l, scopes)?;
                    if !truth(&lv) {
                        return Ok(Value::Bool(false));
                    }
                    let rv = self.eval_expr(r, scopes)?;
                    return Ok(Value::Bool(truth(&rv)));
                }
                if op == "or" {
                    let lv = self.eval_expr(l, scopes)?;
                    if truth(&lv) {
                        return Ok(Value::Bool(true));
                    }
                    let rv = self.eval_expr(r, scopes)?;
                    return Ok(Value::Bool(truth(&rv)));
                }
                let lv = self.eval_expr(l, scopes)?;
                let rv = self.eval_expr(r, scopes)?;
                self.eval_bin_op(op, lv, rv)
                    .map_err(|e| Self::tag_line(*ln, e))
            }
            Expr::Ternary(cond, t_expr, f_expr, _) => {
                let c = self.eval_expr(cond, scopes)?;
                if truth(&c) {
                    self.eval_expr(t_expr, scopes)
                } else {
                    self.eval_expr(f_expr, scopes)
                }
            }
            Expr::Pipe(lhs, fname, args, kwargs, ln) => {
                let mut a = Vec::with_capacity(args.len() + 1);
                a.push(self.eval_expr(lhs, scopes)?);
                for x in args {
                    a.push(self.eval_expr(x, scopes)?);
                }
                let mut k = BTreeMap::new();
                for (key, val) in kwargs {
                    k.insert(key.clone(), self.eval_expr(val, scopes)?);
                }
                self.call(fname, a, k, scopes)
                    .map_err(|e| Self::tag_line(*ln, e))
            }
            Expr::Call(fname, args, kwargs, ln) => {
                let mut a = Vec::with_capacity(args.len());
                for x in args {
                    a.push(self.eval_expr(x, scopes)?);
                }
                let mut k = BTreeMap::new();
                for (key, val) in kwargs {
                    k.insert(key.clone(), self.eval_expr(val, scopes)?);
                }
                self.call(fname, a, k, scopes)
                    .map_err(|e| Self::tag_line(*ln, e))
            }
            Expr::Attr(base, attr, ln) => {
                let owned = match self.var_ref(scopes, base) {
                    Some(_) => None,
                    None => Some(self.eval_expr(base, scopes)?),
                };
                let v = match &owned {
                    Some(v) => Some(v),
                    None => self.var_ref(scopes, base),
                };
                let Some(Value::Mesh(m)) = v else {
                    return Err(format!("line {ln}: expected a mesh"));
                };
                let b = m
                    .mesh
                    .aabb()
                    .ok_or_else(|| format!("line {ln}: mesh is empty and has no bounds"))?;
                let c = b.center();
                let s = b.size();
                Ok(match attr.as_str() {
                    "xmin" => Value::Num(b.min.0),
                    "xmax" => Value::Num(b.max.0),
                    "ymin" => Value::Num(b.min.1),
                    "ymax" => Value::Num(b.max.1),
                    "zmin" => Value::Num(b.min.2),
                    "zmax" => Value::Num(b.max.2),
                    "width" => Value::Num(s.0),
                    "height" => Value::Num(s.1),
                    "depth" => Value::Num(s.2),
                    "center" => list3(c),
                    "size" => list3(s),
                    "top" => list3(V(c.0, b.max.1, c.2)),
                    "bottom" => list3(V(c.0, b.min.1, c.2)),
                    "front" => list3(V(c.0, c.1, b.max.2)),
                    "back" => list3(V(c.0, c.1, b.min.2)),
                    "left" => list3(V(b.max.0, c.1, c.2)),
                    "right" => list3(V(b.min.0, c.1, c.2)),
                    _ => return Err(format!("line {ln}: unknown mesh attribute {attr:?}")),
                })
            }
            Expr::Index(base, idx_expr, ln) => {
                let owned = match self.var_ref(scopes, base) {
                    Some(_) => None,
                    None => Some(self.eval_expr(base, scopes)?),
                };
                let iv = self.eval_expr(idx_expr, scopes)?;
                let b = match &owned {
                    Some(v) => Some(v),
                    None => self.var_ref(scopes, base),
                };
                match b {
                    Some(Value::List(a)) => {
                        let i = number(&iv).map_err(|e| Self::tag_line(*ln, e))?;
                        let idx = if i < 0.0 {
                            a.len() as i64 + i.round() as i64
                        } else {
                            i.round() as i64
                        };
                        if idx < 0 || idx as usize >= a.len() {
                            return Err(format!("line {ln}: list index {idx} out of range"));
                        }
                        Ok(a[idx as usize].clone())
                    }
                    Some(Value::Dict(d)) => {
                        let key = string(&iv).map_err(|e| Self::tag_line(*ln, e))?;
                        d.get(key)
                            .cloned()
                            .ok_or_else(|| format!("line {ln}: missing dict key {key:?}"))
                    }
                    _ => Err(format!("line {ln}: indexing requires a list or dict")),
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn register_material(
        &mut self,
        requested: &str,
        color_val: Option<&Value>,
        metallic_override: Option<f64>,
        roughness_override: Option<f64>,
        double_sided: bool,
        grain: Option<(super::grain::GrainKind, f64)>,
        role: Option<&str>,
    ) -> Result<String, String> {
        let alias = match requested {
            "iron" | "dark_iron" | "cast_iron" => "iron_dark",
            "cloth" | "fabric" | "silk" | "red_cloth" | "crimson" => "lacquer_cloth",
            "blue_cloth" | "navy" => "navy_cloth",
            "bronze" | "copper" => "brass",
            "silver" | "chrome" | "blade" => "steel",
            "flesh" => "skin",
            "timber" | "oak" => "wood",
            other => other,
        };
        let vocab_entry = VOCAB.iter().find(|e| e.0 == alias);
        let (def_hex, def_m, def_r, def_w, def_preset) = match vocab_entry {
            Some(e) => (e.1, e.2, e.3, e.4, e.5),
            None => ("#8c8c8c", 0.05, 0.55, 0.12, "matte"),
        };
        let j = match color_val {
            None => J::Str(def_hex.into()),
            Some(Value::Str(s)) => J::Str(s.clone()),
            Some(Value::List(v)) => J::Arr(
                v.iter()
                    .map(|x| number(x).map(J::Num))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            _ => return Err("color must be a hex string (e.g. \"#7a1a14\") or RGB tuple".into()),
        };
        let (rgb, hex) = parse_srgb(&j, "mat").map_err(|e| e.to_string())?;
        let metallic = metallic_override.unwrap_or(def_m).clamp(0.0, 1.0);
        let roughness = roughness_override.unwrap_or(def_r).clamp(0.04, 1.0);

        let look = role.map_or_else(|| alias.to_owned(), |r| format!("formframe:{r}"));
        let same_mat = |m: &ResolvedMaterial| {
            m.look == look
                && m.srgb_hex == hex
                && (m.metallic - metallic).abs() < 1e-6
                && (m.roughness - roughness).abs() < 1e-6
                && m.double_sided == double_sided
                && m.grain.map(|(g, s)| (g, (s * 1e4).round() as i64))
                    == grain.map(|(g, s)| (g, (s * 1e4).round() as i64))
        };
        let key = match self.materials.get(requested) {
            None => requested.to_owned(),
            Some(existing) if same_mat(existing) => return Ok(requested.to_owned()),
            Some(_) => {
                let mut suffix = 2usize;
                loop {
                    let cand = format!("{requested}_{suffix}");
                    match self.materials.get(&cand) {
                        None => break cand,
                        Some(ex) if same_mat(ex) => return Ok(cand),
                        Some(_) => suffix += 1,
                    }
                }
            }
        };
        self.materials.insert(
            key.clone(),
            ResolvedMaterial {
                name: key.clone(),
                look,
                srgb: rgb,
                srgb_hex: hex,
                linear_rgba: [
                    srgb_to_linear_channel(rgb[0]),
                    srgb_to_linear_channel(rgb[1]),
                    srgb_to_linear_channel(rgb[2]),
                    1.0,
                ],
                metallic,
                roughness,
                wear: def_w,
                shot_preset: def_preset,
                double_sided,
                emissive_linear: None,
                grain,
            },
        );
        Ok(key)
    }

    fn call(
        &mut self,
        name: &str,
        a: Vec<Value>,
        k: BTreeMap<String, Value>,
        scopes: &mut Vec<BTreeMap<String, Value>>,
    ) -> Result<Value, String> {
        if let Some(ufn) = self.funcs.get(name).cloned() {
            let params: Vec<&str> = ufn.params.iter().map(|p| p.0.as_str()).collect();
            self.check_keywords(name, &k, &params)?;
            if self.calls >= MAX_CALLS {
                return Err(format!(
                    "{name}: calls nested deeper than {MAX_CALLS} (endless recursion?)"
                ));
            }
            let mut local = BTreeMap::new();
            for (idx, (pname, def_expr)) in ufn.params.iter().enumerate() {
                let val = if let Some(v) = k.get(pname) {
                    v.clone()
                } else if let Some(v) = a.get(idx) {
                    v.clone()
                } else if let Some(de) = def_expr {
                    self.eval_expr(de, scopes)?
                } else {
                    return Err(format!("function '{name}' missing argument '{pname}'"));
                };
                local.insert(pname.clone(), val);
            }
            scopes.push(local);
            self.calls += 1;
            let res = self.exec_block(&ufn.body, scopes);
            self.calls -= 1;
            scopes.pop();
            return Ok(res?.unwrap_or(Value::None));
        }
        let Some((_, keywords)) = BUILTINS.iter().find(|row| row.0.contains(&name)) else {
            return Err(self.unknown_function(name));
        };
        self.check_keywords(name, &k, keywords)?;
        let out = self.call_builtin(name, a, k)?;
        // Caught here, a non-finite size still has its line. The GLB writer only knows the vertex.
        if let Value::Mesh(m) = &out
            && m.mesh
                .pos
                .iter()
                .any(|p| !(p.0.is_finite() && p.1.is_finite() && p.2.is_finite()))
        {
            return Err(format!(
                "{name}: the mesh has a non-finite size or position (NaN or infinity)"
            ));
        }
        Ok(out)
    }

    fn call_builtin(
        &mut self,
        name: &str,
        a: Vec<Value>,
        k: BTreeMap<String, Value>,
    ) -> Result<Value, String> {
        let arg = |n: usize, key: &str| k.get(key).or_else(|| a.get(n));
        let num = |n: usize, key: &str, default: f64| -> Result<f64, String> {
            match arg(n, key) {
                Some(Value::None) | None => Ok(default),
                Some(v) => number(v),
            }
        };
        let parse_axis = |v: Option<&Value>| -> Result<Dir, String> {
            match v.map(string).transpose()?.unwrap_or("y") {
                "y" | "Y" | "up" => Ok(Dir::Up),
                "x" | "X" | "left" => Ok(Dir::Left),
                "z" | "Z" | "front" => Ok(Dir::Front),
                other => Err(format!("axis must be 'x', 'y', or 'z' (got {other:?})")),
            }
        };
        // Partial sectors take a positional facing. Keep the older positional axis shorthand.
        let sector = |index: usize| -> Result<(Dir, Option<&str>), String> {
            let (axis, facing) = match a.get(index) {
                Some(Value::Str(s))
                    if !matches!(s.as_str(), "x" | "X" | "y" | "Y" | "z" | "Z" | "up") =>
                {
                    (None, Some(s.as_str()))
                }
                axis => (axis, None),
            };
            Ok((
                parse_axis(k.get("axis").or(axis))?,
                k.get("facing")
                    .filter(|v| !matches!(v, Value::None))
                    .map(string)
                    .transpose()?
                    .or(facing),
            ))
        };
        let wrap_mesh = |raw: RawMesh| -> Value {
            Value::Mesh(MeshValue {
                mesh: raw,
                pivot: None,
                mat: "stone".into(),
                deform: None,
                parent_bone: None,
                local: None,
            })
        };

        // 1. Analytic 3D shape primitives & builders
        match name {
            "rock" => {
                let seed = num(0, "seed", 0.)?;
                if !(0.0..=u32::MAX as f64).contains(&seed) || seed.fract() != 0.0 {
                    return Err("rock seed must be a nonnegative 32-bit integer".into());
                }
                let style = arg(1, "style")
                    .map(string)
                    .transpose()?
                    .unwrap_or("fractured");
                if !super::rock::STYLES.contains(&style) {
                    return Err("rock style must be fractured, river or layered".into());
                }
                return Ok(wrap_mesh(super::rock::build(seed as u32, style)));
            }
            "grain_uv" | "bark_uv" => {
                let mut m = mesh(a.first().ok_or("expected local mesh")?)?;
                let seed = num(1, "seed", 0.)?;
                if !(0.0..=u32::MAX as f64).contains(&seed) || seed.fract() != 0.0 {
                    return Err("UV seed must be a nonnegative 32-bit integer".into());
                }
                let seeded = arg(1, "seed").is_some();
                if name == "grain_uv" {
                    if seeded {
                        let seed = seed as u32;
                        if super::board::wear_edges(&mut m.mesh, seed)
                            || super::board::soften(&mut m.mesh, seed)
                        {
                            super::board::vary_edges(&mut m.mesh, seed);
                        }
                    }
                    super::grain_uv::apply(&mut m.mesh);
                    if seeded {
                        super::grain_uv::warp(&mut m.mesh, seed as u32);
                    }
                } else {
                    super::bark_uv::apply(&mut m.mesh).map_err(|e| e.to_string())?;
                    if seeded {
                        super::bark_uv::sculpt(&mut m.mesh, seed as u32)
                            .map_err(|e| e.to_string())?;
                    }
                }
                let h = (seed as u32).wrapping_mul(2654435761);
                for uv in &mut m.mesh.uv {
                    uv[0] += (h & 65535) as f32 / 32768.;
                    uv[1] += (h >> 16) as f32 / 32768.;
                }
                return Ok(Value::Mesh(m));
            }
            "box" => {
                let size = if let Some(v) = k.get("size") {
                    let v = vec3(v)?;
                    [v.0, v.1, v.2]
                } else if let Some(Value::List(_)) = a.first() {
                    let v = vec3(&a[0])?;
                    [v.0, v.1, v.2]
                } else {
                    let w = num(0, "w", 0.1)?;
                    [w, num(1, "h", w)?, num(2, "d", w)?]
                };
                let raw = build_analytic_shape(&ShapeSpec::Box {
                    size,
                    bevel: match arg(3, "bevel") {
                        Some(Value::Str(s)) if s == "micro" => {
                            super::build::mesh::micro_bevel(size)
                        }
                        _ => num(3, "bevel", 0.0)?,
                    },
                    segs: (num(4, "segs", 3.0)? as usize).max(1),
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "sphere" => {
                let s = arg(1, "scale")
                    .filter(|v| !matches!(v, Value::None))
                    .map(vec3)
                    .transpose()?
                    .unwrap_or(V(1.0, 1.0, 1.0));
                let raw = build_analytic_shape(&ShapeSpec::Sphere {
                    r: num(0, "r", 0.1)?,
                    scale: [s.0, s.1, s.2],
                    segs: (num(2, "segs", 24.0)? as usize).max(6),
                    rings: (num(3, "rings", 16.0)? as usize).max(4),
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "cyl" => {
                let r = num(0, "r", 0.05)?;
                let r_top = k
                    .get("r_top")
                    .or_else(|| k.get("r2"))
                    .or_else(|| a.get(2))
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .unwrap_or(r);
                let raw = build_analytic_shape(&ShapeSpec::Cyl {
                    r_bottom: r,
                    r_top,
                    h: num(1, "h", 0.2)?,
                    segs: (num(3, "segs", 24.0)? as usize).max(3),
                    axis: parse_axis(arg(4, "axis"))?,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "cone" => {
                let r = num(
                    0,
                    "r_bottom",
                    k.get("r").map(number).transpose()?.unwrap_or(0.1),
                )?;
                let (top, h) = if a.len() <= 2
                    && !(a.len() == 2 && k.contains_key("h"))
                    && !k.contains_key("r_top")
                    && !k.contains_key("r2")
                {
                    (0.0, num(1, "h", 0.2)?)
                } else {
                    (
                        k.get("r_top")
                            .or_else(|| k.get("r2"))
                            .or_else(|| a.get(1))
                            .map(number)
                            .transpose()?
                            .unwrap_or(0.0),
                        num(2, "h", 0.2)?,
                    )
                };
                let raw = build_analytic_shape(&ShapeSpec::Cone {
                    r_bottom: r,
                    r_top: top,
                    h,
                    segs: (num(3, "segs", 24.0)? as usize).max(3),
                    axis: parse_axis(arg(4, "axis"))?,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "capsule" => {
                let p0 = vec3(arg(0, "a").ok_or("capsule needs start point a=(x,y,z)")?)?;
                let p1 = vec3(arg(1, "b").ok_or("capsule needs end point b=(x,y,z)")?)?;
                let ra = num(2, "ra", k.get("r").map(number).transpose()?.unwrap_or(0.04))?;
                let rb = arg(3, "rb")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .unwrap_or(ra);
                let segs = (num(4, "segs", 20.0)? as usize).max(6);
                return Ok(wrap_mesh(build_capsule_mesh(p0, p1, ra, rb, segs)?));
            }
            "capsule_chain" => {
                let Some(Value::List(items)) = arg(0, "points").or_else(|| k.get("nodes")) else {
                    return Err(
                        "capsule_chain needs [(x, y, z, r), ...] or [((x, y, z), r), ...]".into(),
                    );
                };
                let mut nodes = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Value::List(v) if v.len() == 4 => {
                            nodes.push((
                                V(number(&v[0])?, number(&v[1])?, number(&v[2])?),
                                number(&v[3])?,
                            ));
                        }
                        Value::List(v) if v.len() == 2 => {
                            nodes.push((vec3(&v[0])?, number(&v[1])?));
                        }
                        _ => {
                            return Err(
                                "each capsule_chain item must be (x, y, z, r) or ((x, y, z), r)"
                                    .into(),
                            );
                        }
                    }
                }
                let segs = (num(1, "segs", 20.0)? as usize).max(6);
                let smooth = (num(2, "smooth", 5.0)? as usize).max(1);
                return Ok(wrap_mesh(build_capsule_chain_mesh(&nodes, segs, smooth)?));
            }
            "torus" => {
                let arc_deg = num(2, "arc_deg", 360.0)?;
                let (ax, facing) = sector(5)?;
                let mut raw = build_analytic_shape(&ShapeSpec::Torus {
                    r: num(0, "r", 0.1)?,
                    tube: num(1, "tube", 0.02)?,
                    arc_deg,
                    segs: (num(3, "segs", 32.0)? as usize).max(6),
                    tube_segs: (num(4, "tube_segs", 12.0)? as usize).max(4),
                    axis: ax,
                })
                .map_err(|e| e.to_string())?;
                if ax == Dir::Up {
                    let start_d = k
                        .get("start_deg")
                        .filter(|v| !matches!(v, Value::None))
                        .map(number)
                        .transpose()?;
                    let center_d = k
                        .get("center_deg")
                        .filter(|v| !matches!(v, Value::None))
                        .map(number)
                        .transpose()?;
                    orient_partial_sector_xz(&mut raw, arc_deg, start_d, center_d, facing)?;
                }
                return Ok(wrap_mesh(raw));
            }
            "ring" | "pipe" => {
                let raw = build_analytic_shape(&ShapeSpec::Ring {
                    r_outer: num(0, "r_outer", 0.1)?,
                    r_inner: num(1, "r_inner", 0.08)?,
                    h: num(2, "h", 0.05)?,
                    segs: (num(3, "segs", 32.0)? as usize).max(6),
                    axis: parse_axis(arg(4, "axis"))?,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "tube" => {
                let pts = path3d_list(
                    arg(0, "points")
                        .or_else(|| k.get("path"))
                        .ok_or("tube needs points=[(x,y,z), ...]")?,
                )?;
                let r_start = num(
                    1,
                    "r",
                    k.get("r_start").map(number).transpose()?.unwrap_or(0.01),
                )?;
                let r_end = arg(2, "r_end")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .unwrap_or(r_start);
                let segs = (num(3, "segs", 14.0)? as usize).max(4);
                let smooth = (num(4, "smooth", 4.0)? as usize).min(16);
                let cap = arg(5, "cap").map(truth).unwrap_or(true);
                let path = smooth_catmull_rom(&pts, smooth);
                let raw = build_analytic_shape(&ShapeSpec::Tube {
                    path,
                    r_start,
                    r_end,
                    segs,
                    cap,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "revolve" | "lathe" => {
                let mut prof =
                    poly2d_list(arg(0, "profile").ok_or("revolve needs profile=[(r, y), ...]")?)?;
                let segs = (num(1, "segs", 36.0)? as usize).max(3);
                let angle_deg = num(2, "angle_deg", 360.0)?;
                let (axis, facing) = sector(3)?;
                let s = k
                    .get("scale")
                    .map(vec3)
                    .transpose()?
                    .unwrap_or(V(1.0, 1.0, 1.0));
                // Off the axis, the repeated point marks a closed wall section: see `revolve`.
                if angle_deg.abs() < 359.999
                    && prof.len() > 2
                    && prof.iter().any(|p| p[0] <= 0.0)
                    && (prof[0][0] - prof.last().unwrap()[0])
                        .hypot(prof[0][1] - prof.last().unwrap()[1])
                        < 1e-8
                {
                    prof.pop();
                }
                let mut raw = build_analytic_shape(&ShapeSpec::Revolve {
                    profile: prof,
                    axis,
                    segs,
                    angle_deg,
                    scale: [s.0, s.1, s.2],
                })
                .map_err(|e| e.to_string())?;
                if axis == Dir::Up {
                    let start_d = k
                        .get("start_deg")
                        .filter(|v| !matches!(v, Value::None))
                        .map(number)
                        .transpose()?;
                    let center_d = k
                        .get("center_deg")
                        .filter(|v| !matches!(v, Value::None))
                        .map(number)
                        .transpose()?;
                    orient_partial_sector_xz(&mut raw, angle_deg, start_d, center_d, facing)?;
                }
                return Ok(wrap_mesh(raw));
            }
            "tube_on" => {
                let target = mesh(
                    arg(0, "target")
                        .or_else(|| k.get("on"))
                        .ok_or("tube_on needs target mesh")?,
                )?;
                if target.mesh.is_empty() {
                    return Err("tube_on target mesh is empty".into());
                }
                let pts = path3d_list(
                    arg(1, "points")
                        .or_else(|| k.get("path"))
                        .ok_or("tube_on needs points=[(x,y,z), ...]")?,
                )?;
                let r_start = num(
                    2,
                    "r",
                    k.get("r_start").map(number).transpose()?.unwrap_or(0.005),
                )?;
                let r_end = arg(3, "r_end")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .unwrap_or(r_start);
                let sink = num(4, "sink", 0.35)?;
                let segs = (num(5, "segs", 12.0)? as usize).max(4);
                let smooth = (num(6, "smooth", 4.0)? as usize).min(16);
                let cap = arg(7, "cap").map(truth).unwrap_or(true);
                let raw_curve = smooth_catmull_rom(&pts, smooth);
                let ttris: Vec<[usize; 3]> = target
                    .mesh
                    .tris
                    .iter()
                    .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
                    .collect();
                let bvh = crate::mesh_bvh::FlatBvh::build(&target.mesh.pos, &ttris);
                let n_pts = raw_curve.len().max(1);
                let snapped: Vec<V> = raw_curve
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let frac = if n_pts <= 1 {
                            0.0
                        } else {
                            i as f64 / (n_pts - 1) as f64
                        };
                        let r_here = r_start + (r_end - r_start) * frac;
                        let (_, q, sn) = bvh.nearest_surface(p, &target.mesh.pos, &ttris);
                        q + sn * (r_here * (1.0 - 2.0 * sink))
                    })
                    .collect();
                let raw = build_analytic_shape(&ShapeSpec::Tube {
                    path: snapped,
                    r_start,
                    r_end,
                    segs,
                    cap,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "equalize_uv_density" => {
                if !a.is_empty() || !k.is_empty() {
                    return Err("equalize_uv_density() takes no arguments".into());
                }
                self.equalize_uv_density = true;
                return Ok(Value::None);
            }
            "patch" => {
                let Some(Value::List(rows)) = arg(0, "rows") else {
                    return Err("patch needs rows of 3D points".into());
                };
                let rows = rows
                    .iter()
                    .map(path3d_list)
                    .collect::<Result<Vec<_>, _>>()?;
                let wrap = arg(1, "wrap").is_some_and(truth);
                return super::build::mesh::patch(&rows, wrap, self.equalize_uv_density)
                    .map(wrap_mesh)
                    .map_err(|e| e.to_string());
            }
            "loft" => {
                let sec_val = arg(0, "sections").ok_or("loft needs sections=[(y, poly2d), ...]")?;
                let Value::List(sec_items) = sec_val else {
                    return Err("loft sections must be a list of (y, poly2d) pairs".into());
                };
                if sec_items.len() < 2 {
                    return Err("loft needs at least 2 sections".into());
                }
                let mut parsed: Vec<(f64, Vec<[f64; 2]>)> = Vec::with_capacity(sec_items.len());
                let mut max_n = 0usize;
                for item in sec_items {
                    let Value::List(pair) = item else {
                        return Err("each loft section must be (y, poly2d)".into());
                    };
                    if pair.len() != 2 {
                        return Err("each loft section must be (y, poly2d)".into());
                    }
                    let y = number(&pair[0])?;
                    let poly = match &pair[1] {
                        Value::List(pts) if pts.len() == 2 && matches!(pts[0], Value::Num(_)) => {
                            vec![[number(&pts[0])?, number(&pts[1])?]]
                        }
                        other => poly2d_list(other)?,
                    };
                    max_n = max_n.max(poly.len());
                    parsed.push((y, poly));
                }
                max_n = max_n.max(3);
                // Resampling below already allocates max_n points per section.
                super::build::check_grid(max_n.saturating_add(1), parsed.len().saturating_add(2))?;
                let mut sections: Vec<(f64, Vec<[f64; 2]>)> = Vec::with_capacity(parsed.len());
                for (y, p) in parsed {
                    let ring = resample_closed_poly2d(&p, max_n);
                    let aligned = if let Some((_, prev_ring)) = sections.last() {
                        align_loft_ring(prev_ring, &ring)
                    } else {
                        ring
                    };
                    sections.push((y, aligned));
                }
                let closed_caps = arg(1, "closed_caps").map(truth).unwrap_or(true);
                let along = parse_axis(arg(2, "axis").or_else(|| k.get("along")))?;
                let raw = build_analytic_shape(&ShapeSpec::Loft {
                    along,
                    sections,
                    closed_caps,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "sweep" => {
                let profile = poly2d_list(
                    arg(0, "section")
                        .or_else(|| k.get("profile"))
                        .ok_or("sweep needs section")?,
                )?;
                let pts = path3d_list(arg(1, "path").ok_or("sweep needs path=[(x,y,z), ...]")?)?;
                let scale_end = num(2, "scale_end", 1.0)?;
                let twist_deg = num(3, "twist_deg", 0.0)?;
                let smooth = (num(4, "smooth", 4.0)? as usize).min(16);
                let closed_caps = arg(5, "closed_caps").map(truth).unwrap_or(true);
                let path = smooth_catmull_rom(&pts, smooth);
                let raw = build_analytic_shape(&ShapeSpec::Sweep {
                    profile,
                    path,
                    scale_end,
                    twist_deg,
                    closed_caps,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            "extrude" | "extrude2d" => {
                let polygon = poly2d_list(
                    arg(0, "polygon")
                        .or_else(|| k.get("poly"))
                        .or_else(|| k.get("poly2d"))
                        .ok_or("extrude needs polygon")?,
                )?;
                let end = a.get(2).filter(|v| number(v).is_ok());
                let (from, to) = if k.contains_key("from_v") || k.contains_key("to_v") {
                    (num(1, "from_v", -0.05)?, num(2, "to_v", 0.05)?)
                } else if k.contains_key("from") || k.contains_key("to") {
                    (num(1, "from", -0.05)?, num(2, "to", 0.05)?)
                } else if let Some(v) = end {
                    (number(&a[1])?, number(v)?)
                } else {
                    let depth = num(
                        1,
                        "depth",
                        k.get("h").map(number).transpose()?.unwrap_or(0.05),
                    )?;
                    (-depth * 0.5, depth * 0.5)
                };
                let axis = match arg(if end.is_some() { 3 } else { 2 }, "axis") {
                    Some(v) => parse_axis(Some(v))?,
                    None => Dir::Front,
                };
                let raw = build_analytic_shape(&ShapeSpec::Extrude2d {
                    polygon,
                    from,
                    to,
                    axis,
                })
                .map_err(|e| e.to_string())?;
                return Ok(wrap_mesh(raw));
            }
            _ => {}
        }

        // 2. Math, 2D sections, transforms, arrays, surface projection, CSG, materials & scene helpers
        match name {
            "sin" | "cos" | "tan" | "asin" | "acos" | "sqrt" | "abs" | "rad" | "deg" | "floor"
            | "ceil" | "round" | "int" | "float" => {
                let x = num(0, "x", 0.0)?;
                Ok(Value::Num(match name {
                    "sin" => x.sin(),
                    "cos" => x.cos(),
                    "tan" => x.tan(),
                    "asin" => x.clamp(-1.0, 1.0).asin(),
                    "acos" => x.clamp(-1.0, 1.0).acos(),
                    "sqrt" => x.max(0.0).sqrt(),
                    "abs" => x.abs(),
                    "rad" => x.to_radians(),
                    "deg" => x.to_degrees(),
                    "floor" | "int" => x.floor(),
                    "ceil" => x.ceil(),
                    "round" => x.round(),
                    _ => x,
                }))
            }
            "atan2" => Ok(Value::Num(num(0, "y", 0.0)?.atan2(num(1, "x", 1.0)?))),
            "min" | "max" => {
                let values: Vec<Value> = if a.len() == 1 {
                    if let Value::List(v) = &a[0] {
                        v.clone()
                    } else {
                        a.clone()
                    }
                } else {
                    a.clone()
                };
                let mut it = values.iter();
                let mut v = number(it.next().ok_or("min/max needs an argument")?)?;
                for x in it {
                    v = if name == "min" {
                        v.min(number(x)?)
                    } else {
                        v.max(number(x)?)
                    };
                }
                Ok(Value::Num(v))
            }
            "clamp" => Ok(Value::Num(
                num(0, "x", 0.0)?
                    .max(num(1, "lo", 0.0)?)
                    .min(num(2, "hi", 1.0)?),
            )),
            "lerp" => {
                let x = num(0, "a", 0.0)?;
                Ok(Value::Num(x + (num(1, "b", 1.0)? - x) * num(2, "t", 0.0)?))
            }
            "len" => match a.first() {
                Some(Value::List(v)) => Ok(Value::Num(v.len() as f64)),
                Some(Value::Dict(d)) => Ok(Value::Num(d.len() as f64)),
                Some(Value::Str(v)) => Ok(Value::Num(v.chars().count() as f64)),
                _ => Err("len expects a list, dict, or string".into()),
            },
            "enumerate" => {
                let Some(Value::List(items)) = a.first() else {
                    return Err("enumerate expects a list".into());
                };
                let start = num(1, "start", 0.0)?;
                Ok(Value::List(
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, v)| Value::List(vec![Value::Num(start + i as f64), v.clone()]))
                        .collect(),
                ))
            }
            "zip" => {
                let (Some(Value::List(xs)), Some(Value::List(ys))) = (a.first(), a.get(1)) else {
                    return Err("zip expects two lists".into());
                };
                Ok(Value::List(
                    xs.iter()
                        .zip(ys.iter())
                        .map(|(x, y)| Value::List(vec![x.clone(), y.clone()]))
                        .collect(),
                ))
            }
            "range" => {
                let (start, end, step) = if a.len() == 1 {
                    (0.0, num(0, "end", 0.0)?.round(), 1.0)
                } else {
                    (
                        num(0, "start", 0.0)?.round(),
                        num(1, "end", 0.0)?.round(),
                        num(2, "step", 1.0)?.round(),
                    )
                };
                if step == 0.0 || ![start, end, step].iter().all(|x| x.is_finite()) {
                    return Err("range requires finite bounds and a nonzero step".into());
                }
                let mut out = Vec::new();
                let mut x = start;
                while if step > 0.0 { x < end } else { x > end } {
                    if out.len() >= 100_000 {
                        return Err("range exceeds 100000 items".into());
                    }
                    out.push(Value::Num(x));
                    x += step;
                }
                Ok(Value::List(out))
            }
            "poly2d" => Ok(a.first().cloned().unwrap_or(Value::List(Vec::new()))),
            "pleated2d" | "pleated_circ" => {
                let rx = num(0, "r", 0.12)?;
                let folds = num(1, "folds", 12.0)?.round().max(1.0);
                let depth = num(2, "depth", 0.008)?;
                let n = num(3, "segs", (folds * 6.0).clamp(32.0, 192.0))?
                    .round()
                    .clamp(8.0, 4096.0);
                let rz = arg(4, "rz")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .unwrap_or(rx);
                Ok(Value::List(
                    (0..n as usize)
                        .map(|i| {
                            let t = TAU * i as f64 / n;
                            let dr = depth * (folds * t).cos();
                            Value::List(vec![
                                Value::Num((rx + dr).max(1e-4) * t.cos()),
                                Value::Num((rz + dr).max(1e-4) * t.sin()),
                            ])
                        })
                        .collect(),
                ))
            }
            "circ" | "circle" | "ellipse" | "ngon" => {
                let rx = num(0, if name == "ellipse" { "rx" } else { "r" }, 0.1)?;
                let rz = if name == "ellipse" {
                    num(1, "rz", rx)?
                } else {
                    rx
                };
                let n = if name == "ellipse" {
                    num(2, "segs", 24.0)?
                } else if name == "ngon" {
                    num(1, "sides", 6.0)?
                } else {
                    num(1, "segs", 24.0)?
                }
                .round();
                if !(3.0..=4096.0).contains(&n) {
                    return Err("segment count must be in 3..=4096".into());
                }
                Ok(Value::List(
                    (0..n as usize)
                        .map(|i| {
                            let t = TAU * i as f64 / n;
                            Value::List(vec![Value::Num(rx * t.cos()), Value::Num(rz * t.sin())])
                        })
                        .collect(),
                ))
            }
            "rect2d" => {
                let hw = num(0, "w", 0.1)? * 0.5;
                let hd = num(1, "d", 0.1)? * 0.5;
                let bev = num(2, "bevel", 0.0)?.clamp(0.0, hw.min(hd) * 0.95);
                let pts = if bev <= 1e-7 {
                    vec![(-hw, -hd), (hw, -hd), (hw, hd), (-hw, hd)]
                } else {
                    vec![
                        (-hw + bev, -hd),
                        (hw - bev, -hd),
                        (hw, -hd + bev),
                        (hw, hd - bev),
                        (hw - bev, hd),
                        (-hw + bev, hd),
                        (-hw, hd - bev),
                        (-hw, -hd + bev),
                    ]
                };
                Ok(Value::List(
                    pts.into_iter()
                        .map(|(x, y)| Value::List(vec![Value::Num(x), Value::Num(y)]))
                        .collect(),
                ))
            }
            "diamond2d" => {
                let hw = num(0, "w", 0.05)?.max(1e-5) * 0.5;
                let hd = num(1, "d", 0.014)?.max(1e-5) * 0.5;
                let fuller = num(2, "fuller", 0.0)?.clamp(0.0, hd * 0.82);
                let pts = if fuller <= 1e-7 {
                    vec![(hw, 0.0), (0.0, hd), (-hw, 0.0), (0.0, -hd)]
                } else {
                    let fw = num(3, "fuller_w", hw * 0.34)?.clamp(hw * 0.08, hw * 0.78);
                    let shoulder_z = hd * (1.0 - fw / hw);
                    let valley_z = (shoulder_z - fuller).max(hd * 0.12);
                    let mid_w = fw * 0.5;
                    let mid_z = valley_z + (shoulder_z - valley_z) * 0.25;
                    vec![
                        (hw, 0.0),
                        (fw, shoulder_z),
                        (mid_w, mid_z),
                        (0.0, valley_z),
                        (-mid_w, mid_z),
                        (-fw, shoulder_z),
                        (-hw, 0.0),
                        (-fw, -shoulder_z),
                        (-mid_w, -mid_z),
                        (0.0, -valley_z),
                        (mid_w, -mid_z),
                        (fw, -shoulder_z),
                    ]
                };
                Ok(Value::List(
                    pts.into_iter()
                        .map(|(x, y)| Value::List(vec![Value::Num(x), Value::Num(y)]))
                        .collect(),
                ))
            }
            "move" | "at" | "translate" => {
                let mut m = mesh(a.first().ok_or("move needs a mesh")?)?;
                let v = if let Some(Value::List(_)) = a.get(1) {
                    vec3(&a[1])?
                } else {
                    V(num(1, "x", 0.0)?, num(2, "y", 0.0)?, num(3, "z", 0.0)?)
                };
                anchor(&mut m);
                for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                    *p = *p + v;
                }
                Ok(Value::Mesh(m))
            }
            "rot" | "rot_x" | "rot_y" | "rot_z" | "aim" => {
                let mut m = mesh(a.first().ok_or("rotation needs a mesh")?)?;
                let q = if name == "aim" {
                    Q::arc(
                        vec3(a.get(1).ok_or("aim needs source vector")?)?,
                        vec3(a.get(2).ok_or("aim needs target vector")?)?,
                    )
                } else {
                    let d = if name == "rot" {
                        if let Some(Value::List(_)) = a.get(1) {
                            let r = vec3(&a[1])?;
                            [r.0, r.1, r.2]
                        } else {
                            [num(1, "rx", 0.0)?, num(2, "ry", 0.0)?, num(3, "rz", 0.0)?]
                        }
                    } else {
                        let v = num(1, "deg", 0.0)?;
                        match name {
                            "rot_x" => [v, 0.0, 0.0],
                            "rot_y" => [0.0, v, 0.0],
                            _ => [0.0, 0.0, v],
                        }
                    };
                    super::units::solve_rotation(None, Some(d), V(0.0, 0.0, 1.0))
                };
                anchor(&mut m);
                for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                    *p = q.rot(*p);
                }
                for n in &mut m.mesh.nrm {
                    *n = q.rot(*n);
                }
                Ok(Value::Mesh(m))
            }
            "align_ymin" | "align_z0" | "align_ymax" | "on_top_of" | "below" | "center_xz" => {
                let mut m = mesh(a.first().ok_or("alignment needs a mesh")?)?;
                let b = m.mesh.aabb().ok_or("mesh has no bounds")?;
                anchor(&mut m);
                if name == "align_z0" {
                    let dz = num(1, "z", 0.0)? - b.min.2;
                    for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                        p.2 += dz;
                    }
                    return Ok(Value::Mesh(m));
                }
                if name == "center_xz" {
                    let c = b.center();
                    for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                        p.0 -= c.0;
                        p.2 -= c.2;
                    }
                    return Ok(Value::Mesh(m));
                }
                let y = if name == "on_top_of" || name == "below" {
                    let target = mesh(a.get(1).ok_or("alignment needs a target mesh")?)?;
                    let t = target.mesh.aabb().ok_or("target mesh has no bounds")?;
                    if name == "on_top_of" {
                        t.max.1 + num(2, "gap", 0.0)?
                    } else {
                        t.min.1 - num(2, "gap", 0.0)?
                    }
                } else {
                    num(1, "y", 0.0)?
                };
                let dy = y - if name == "align_ymax" || name == "below" {
                    b.max.1
                } else {
                    b.min.1
                };
                for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                    p.1 += dy;
                }
                Ok(Value::Mesh(m))
            }
            "scale" | "mirror_x" | "mirror_z" | "flip_x" => {
                let mut m = mesh(a.first().ok_or("scale/mirror needs a mesh")?)?;
                let original =
                    if name.starts_with("mirror_") && arg(1, "keep").map(truth).unwrap_or(true) {
                        Some(m.mesh.clone())
                    } else {
                        None
                    };
                let (x, y, z) = if name == "scale" {
                    if let Some(Value::List(_)) = a.get(1) {
                        let s = vec3(&a[1])?;
                        (s.0, s.1, s.2)
                    } else {
                        let sx = num(1, "sx", 1.0)?;
                        (sx, num(2, "sy", sx)?, num(3, "sz", sx)?)
                    }
                } else if name == "mirror_z" {
                    (1.0, 1.0, -1.0)
                } else {
                    (-1.0, 1.0, 1.0)
                };
                if x == 0.0 || y == 0.0 || z == 0.0 {
                    return Err("scale factors must be nonzero".into());
                }
                // Scale changes physical size, so locals scale too (exact unless scaled non-uniformly after a rotation).
                let n = m.mesh.pos.len();
                if let Some(lp) = m.local.as_mut().filter(|l| l.len() == n) {
                    for p in lp {
                        *p = V(p.0 * x, p.1 * y, p.2 * z);
                    }
                }
                for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                    p.0 *= x;
                    p.1 *= y;
                    p.2 *= z;
                }
                for n in &mut m.mesh.nrm {
                    *n = V(n.0 / x, n.1 / y, n.2 / z).unit();
                }
                if x * y * z < 0.0 {
                    for t in &mut m.mesh.tris {
                        t.swap(1, 2);
                    }
                }
                if let Some(original) = original {
                    m.local = None;
                    m.mesh = super::boolean::mesh_union(&original, &m.mesh);
                }
                Ok(Value::Mesh(m))
            }
            "radial" => {
                let mut m = mesh(a.first().ok_or("radial needs a mesh")?)?;
                let n = num(1, "n", 6.0)?.round() as usize;
                let r = num(2, "r", 0.0)?;
                let arc_deg = num(3, "arc_deg", 360.0)?;
                let start_deg = num(4, "start_deg", 0.0)?;
                let full_circle = (arc_deg.abs() - 360.0).abs() < 1e-4;
                m.local = None;
                m.mesh = super::build::copies(&m.mesh, n, |i, positions, normals| {
                    let frac = if full_circle || n <= 1 {
                        i as f64 / n as f64
                    } else {
                        i as f64 / (n - 1) as f64
                    };
                    let deg = start_deg + arc_deg * frac;
                    let q =
                        super::units::solve_rotation(None, Some([0.0, deg, 0.0]), V(0.0, 0.0, 1.0));
                    for p in positions {
                        *p = q.rot(*p + V(r, 0.0, 0.0));
                    }
                    for nm in normals {
                        *nm = q.rot(*nm);
                    }
                })?;
                Ok(Value::Mesh(m))
            }
            "linear_array" => {
                let mut m = mesh(a.first().ok_or("linear_array needs a mesh")?)?;
                let n = num(1, "n", 2.0)?.round() as usize;
                let step = if let Some(Value::List(_)) = a.get(2) {
                    vec3(&a[2])?
                } else {
                    V(num(2, "dx", 0.0)?, num(3, "dy", 0.0)?, num(4, "dz", 0.0)?)
                };
                m.local = None;
                m.mesh = super::build::copies(&m.mesh, n, |i, positions, _| {
                    let d = step * (i as f64);
                    for p in positions {
                        *p = *p + d;
                    }
                })?;
                Ok(Value::Mesh(m))
            }
            "grid_array" => {
                let mut m = mesh(a.first().ok_or("grid_array needs a mesh")?)?;
                let nx = num(1, "nx", 2.0)?.round() as usize;
                let nz = num(2, "nz", 2.0)?.round() as usize;
                let dx = num(3, "dx", 0.05)?;
                let dz = num(4, "dz", 0.05)?;
                let centered = arg(5, "centered").map(truth).unwrap_or(true);
                let ox = if centered {
                    -(nx as f64 - 1.0) * dx * 0.5
                } else {
                    0.0
                };
                let oz = if centered {
                    -(nz as f64 - 1.0) * dz * 0.5
                } else {
                    0.0
                };
                let count = nx.checked_mul(nz).ok_or("grid_array count overflow")?;
                m.local = None;
                m.mesh = super::build::copies(&m.mesh, count, |i, positions, _| {
                    let (ix, iz) = (i / nz, i % nz);
                    let d = V(ox + ix as f64 * dx, 0.0, oz + iz as f64 * dz);
                    for p in positions {
                        *p = *p + d;
                    }
                })?;
                Ok(Value::Mesh(m))
            }
            "project_rows" => {
                let mut stud = mesh(a.first().ok_or("project_rows needs an item mesh")?)?;
                let target = mesh(
                    arg(1, "on")
                        .or_else(|| k.get("target"))
                        .ok_or("project_rows needs target mesh")?,
                )?;
                let tb = target.mesh.aabb().ok_or("target mesh is empty")?;
                let y_from = num(2, "y_from", tb.min.1 + 0.04)?;
                let y_to = num(3, "y_to", tb.max.1 - 0.04)?;
                let rows = num(4, "rows", 6.0)?.round() as usize;
                let spacing = num(5, "spacing", 0.045)?;
                let count_per_row = arg(6, "count")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .map(|c| c.round() as usize);
                if count_per_row.is_none() && (!spacing.is_finite() || spacing <= 0.) {
                    return Err("project_rows spacing must be positive".into());
                }
                let sink_f = num(7, "sink", 0.35)?;
                let stagger = arg(8, "stagger").map(truth).unwrap_or(true);
                let angle_range_deg = match k.get("angle_range") {
                    Some(Value::List(pair)) if pair.len() == 2 => {
                        Some([number(&pair[0])?, number(&pair[1])?])
                    }
                    _ => None,
                };
                let mode = PatternMode::Rows {
                    on: "target".into(),
                    from: RegionBound::WorldY(y_from),
                    to: RegionBound::WorldY(y_to),
                    rows,
                    spacing,
                    count_per_row,
                    sink: SinkSpec::Fraction(sink_f),
                    stagger,
                    angle_range_deg,
                };
                let resolve_y = |b: &RegionBound| -> R<f64> {
                    match b {
                        RegionBound::WorldY(y) => Ok(*y),
                        RegionBound::AnchorOffset { dy, .. } => Ok(*dy),
                    }
                };
                let resolve_anchor = |_ar: &super::types::AnchorRef| -> R<(V, V)> {
                    Ok((V::default(), V(0.0, 0.0, 1.0)))
                };
                stud.mesh = build_pattern(
                    &mode,
                    &stud.mesh,
                    Some(&target.mesh),
                    &resolve_y,
                    &resolve_anchor,
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Mesh(stud))
            }
            "project_along" => {
                let mut stud = mesh(a.first().ok_or("project_along needs an item mesh")?)?;
                let curve = path3d_list(
                    arg(1, "curve").ok_or("project_along needs curve=[(x,y,z), ...]")?,
                )?;
                let target = arg(2, "on")
                    .filter(|v| !matches!(v, Value::None))
                    .map(mesh)
                    .transpose()?;
                let count = arg(3, "count")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?
                    .map(|c| (c.round() as usize).max(1));
                let spacing = arg(4, "spacing")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?;
                let sink_f = num(5, "sink", 0.35)?;
                let mode = PatternMode::Along {
                    on: target.as_ref().map(|_| "target".into()),
                    curve,
                    count,
                    spacing,
                    sink: SinkSpec::Fraction(sink_f),
                };
                let resolve_y = |_b: &RegionBound| -> R<f64> { Ok(0.0) };
                let resolve_anchor = |_ar: &super::types::AnchorRef| -> R<(V, V)> {
                    Ok((V::default(), V(0.0, 0.0, 1.0)))
                };
                stud.mesh = build_pattern(
                    &mode,
                    &stud.mesh,
                    target.as_ref().map(|t| &t.mesh),
                    &resolve_y,
                    &resolve_anchor,
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Mesh(stud))
            }
            "add" | "cut" | "intersect" => {
                let mut m = mesh(a.first().ok_or("boolean needs a mesh")?)?;
                let b = mesh(a.get(1).ok_or("boolean needs a second mesh")?)?;
                m.local = None;
                m.mesh = match name {
                    "add" => super::boolean::mesh_union(&m.mesh, &b.mesh),
                    "cut" => {
                        super::boolean::mesh_cut(&m.mesh, &b.mesh).map_err(|e| e.to_string())?
                    }
                    _ => super::boolean::mesh_intersect(&m.mesh, &b.mesh)
                        .map_err(|e| e.to_string())?,
                };
                Ok(Value::Mesh(m))
            }
            "blend" | "smooth_union" => {
                let mut m = mesh(a.first().ok_or("blend needs a first mesh")?)?;
                let b = mesh(
                    arg(1, "other")
                        .or_else(|| k.get("b"))
                        .ok_or("blend needs a second mesh")?,
                )?;
                let r = num(2, "r", 0.025)?;
                let voxel = arg(3, "voxel")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?;
                m.local = None;
                m.mesh = build_smooth_blend_mesh(&m.mesh, &b.mesh, r, voxel)?;
                Ok(Value::Mesh(m))
            }
            "snap_to" | "on_surface" => {
                let mut m = mesh(a.first().ok_or("snap_to needs a mesh")?)?;
                let target = mesh(
                    arg(1, "target")
                        .or_else(|| k.get("on"))
                        .ok_or("snap_to needs target mesh")?,
                )?;
                let mb = m.mesh.aabb().ok_or("snap_to source mesh is empty")?;
                let tb = target.mesh.aabb().ok_or("snap_to target mesh is empty")?;
                let mc = mb.center();
                let tc = tb.center();
                let out_dir = match arg(2, "dir").filter(|v| !matches!(v, Value::None)) {
                    Some(Value::Str(s)) => match s.as_str() {
                        "front" | "+z" => V(0.0, 0.0, 1.0),
                        "back" | "-z" => V(0.0, 0.0, -1.0),
                        "left" | "+x" => V(1.0, 0.0, 0.0),
                        "right" | "-x" => V(-1.0, 0.0, 0.0),
                        "up" | "+y" => V(0.0, 1.0, 0.0),
                        "down" | "-y" => V(0.0, -1.0, 0.0),
                        other => return Err(format!("unknown snap_to dir {other:?}")),
                    },
                    Some(v) => {
                        let dv = vec3(v)?;
                        if dv.len() > 1e-12 {
                            dv.unit()
                        } else {
                            V(0.0, 0.0, 1.0)
                        }
                    }
                    None => {
                        let radial = V(mc.0 - tc.0, (mc.1 - tc.1) * 0.25, mc.2 - tc.2);
                        if radial.len() > 1e-9 {
                            radial.unit()
                        } else {
                            V(0.0, 0.0, 1.0)
                        }
                    }
                };
                let sink = num(3, "sink", 0.002)?;
                let align_n = arg(4, "align_normal").map(truth).unwrap_or(false);
                // Crossing of the line `o + t * out_dir` with a triangle (edge-inclusive Moller-Trumbore,
                // any sign of t) as (t, unnormalized face normal).
                let cross = |o: V, [p0, p1, p2]: [V; 3]| -> Option<(f64, V)> {
                    let (e1, e2) = (p1 - p0, p2 - p0);
                    let h = out_dir.cross(e2);
                    let det = e1.dot(h);
                    if det.abs() <= 1e-12 * e1.len() * e2.len() {
                        return None;
                    }
                    let s = o - p0;
                    let q = s.cross(e1);
                    let (u, v) = (s.dot(h) / det, out_dir.dot(q) / det);
                    (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9)
                        .then(|| (e2.dot(q) / det, e1.cross(e2)))
                };
                let (tpos, ttris) = (&target.mesh.pos, &target.mesh.tris);
                // The outermost target face on the part's center line gives the align normal.
                let (_, face_n) = ttris
                    .iter()
                    .filter_map(|t| cross(mc, t.map(|i| tpos[i as usize])))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .ok_or(
                        "snap_to: no target surface on the line through the part's center along dir; move the part so that line crosses the target",
                    )?;
                if align_n {
                    let q_rot = Q::arc(V::Y, face_n);
                    anchor(&mut m);
                    for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                        *p = mc + q_rot.rot(*p - mc);
                    }
                    for n in &mut m.mesh.nrm {
                        *n = q_rot.rot(*n);
                    }
                }
                // Slide in from far out along -out_dir to the first touch: the latest crossing of a part
                // vertex with the target, or of a target vertex with the part (a wide flat face can touch
                // between its corners). Only faces/vertices over the part's footprint across out_dir count.
                // shortcut: brute force O(footprint faces x part vertices), fine for small snapped parts;
                // use the target's FlatBvh if big parts get snapped onto big targets.
                let side = out_dir
                    .cross(if out_dir.0.abs() < 0.9 {
                        V(1.0, 0.0, 0.0)
                    } else {
                        V::Y
                    })
                    .unit();
                let up = out_dir.cross(side);
                let span = |ps: &[V]| {
                    ps.iter().fold(
                        [
                            f64::INFINITY,
                            f64::NEG_INFINITY,
                            f64::INFINITY,
                            f64::NEG_INFINITY,
                        ],
                        |[a, b, c, d], p| {
                            let (x, y) = (p.dot(side), p.dot(up));
                            [a.min(x), b.max(x), c.min(y), d.max(y)]
                        },
                    )
                };
                let foot = span(&m.mesh.pos);
                let over = |[a, b, c, d]: [f64; 4]| {
                    a <= foot[1] && b >= foot[0] && c <= foot[3] && d >= foot[2]
                };
                let (pos, tris) = (&m.mesh.pos, &m.mesh.tris);
                let part_hits = ttris
                    .iter()
                    .map(|t| t.map(|i| tpos[i as usize]))
                    .filter(|c| over(span(c)))
                    .flat_map(move |c| {
                        pos.iter().filter_map(move |&p| cross(p, c)).map(|(t, _)| t)
                    });
                let target_hits = tpos
                    .iter()
                    .filter(|q| over(span(&[**q])))
                    .flat_map(move |&q| {
                        tris.iter()
                            .filter_map(move |t| cross(q, t.map(|i| pos[i as usize])))
                            .map(|(t, _)| -t)
                    });
                let touch = part_hits
                    .chain(target_hits)
                    .fold(f64::NEG_INFINITY, f64::max);
                if touch == f64::NEG_INFINITY {
                    return Err(
                        "snap_to: the part never touches target_mesh while sliding along dir; move it so it overlaps the target seen along dir".into(),
                    );
                }
                let shift = out_dir * (touch - sink);
                anchor(&mut m);
                for p in m.mesh.pos.iter_mut().chain(&mut m.pivot) {
                    *p = *p + shift;
                }
                Ok(Value::Mesh(m))
            }
            // Tree generators keep two shared prototypes until the final mesh write.
            // Match scale | rot_z | aim | move exactly, including local UV coordinates.
            "_sprigs" => {
                let [Value::Mesh(left), Value::Mesh(right), Value::List(rows)] = a.as_slice()
                else {
                    return Err("_sprigs expects two meshes and a list of placements".into());
                };
                let mut raw = RawMesh::default();
                let mut local = Vec::new();
                let forward = V(0., 0., 1.);
                for row in rows {
                    let Value::List(fields) = row else {
                        return Err("expected sprig placement".into());
                    };
                    let [id, scale, roll, dir, at] = fields.as_slice() else {
                        return Err(
                            "expected sprig (template, scale, roll, direction, position)".into(),
                        );
                    };
                    let src = match number(id)? {
                        0. => left,
                        1. => right,
                        _ => return Err("sprig template must be 0 or 1".into()),
                    };
                    let s = number(scale)?;
                    if !s.is_finite() || s <= 0. {
                        return Err("sprig scale must be positive and finite".into());
                    }
                    let spin =
                        super::units::solve_rotation(None, Some([0., 0., number(roll)?]), forward);
                    let aim = Q::arc(forward, vec3(dir)?);
                    let offset = vec3(at)?;
                    let rotate = |v| aim.rot(spin.rot(v));
                    let base = raw.pos.len() as u32;
                    raw.pos
                        .extend(src.mesh.pos.iter().map(|&v| rotate(v * s) + offset));
                    raw.nrm.extend(
                        src.mesh
                            .nrm
                            .iter()
                            .map(|v| rotate(V(v.0 / s, v.1 / s, v.2 / s).unit())),
                    );
                    local.extend(
                        live_local(src)
                            .unwrap_or(&src.mesh.pos)
                            .iter()
                            .map(|&v| v * s),
                    );
                    raw.uv.extend_from_slice(&src.mesh.uv);
                    raw.tris
                        .extend(src.mesh.tris.iter().map(|t| t.map(|i| i + base)));
                }
                let Value::Mesh(mut out) = wrap_mesh(raw) else {
                    unreachable!()
                };
                out.local = Some(local);
                Ok(Value::Mesh(out))
            }
            "union_all" | "merge" => {
                let items: Vec<Value> = if a.len() == 1 {
                    match &a[0] {
                        Value::List(v) => v.clone(),
                        other => vec![other.clone()],
                    }
                } else {
                    a
                };
                if items.is_empty() {
                    return Ok(wrap_mesh(RawMesh::default()));
                }
                let first = mesh(&items[0])?;
                let parts: Vec<MeshValue> =
                    items.iter().map(mesh).collect::<Result<Vec<_>, _>>()?;
                let local = parts.iter().any(|m| live_local(m).is_some()).then(|| {
                    parts
                        .iter()
                        .flat_map(|m| live_local(m).unwrap_or(&m.mesh.pos))
                        .copied()
                        .collect()
                });
                let raws: Vec<RawMesh> = parts.into_iter().map(|m| m.mesh).collect();
                let mut out = first;
                out.mesh = merge_raw_meshes(&raws);
                out.local = local;
                Ok(Value::Mesh(out))
            }
            "slice" => {
                let mut m = mesh(a.first().ok_or("slice needs a mesh")?)?;
                let n = arg(1, "normal")
                    .map(vec3)
                    .transpose()?
                    .unwrap_or(V(0.0, 1.0, 0.0));
                let pt = arg(2, "point")
                    .map(vec3)
                    .transpose()?
                    .unwrap_or(V(0.0, 0.0, 0.0));
                let cap = arg(3, "cap").map(truth).unwrap_or(true);
                let op = FinishOp::Slice(SliceOp {
                    point: Some(pt),
                    anchor: None,
                    normal_dir: None,
                    normal_vec: Some(n),
                    use_bbox_center: false,
                    cap,
                });
                m.local = None;
                m.mesh = finalize_part_mesh(
                    m.mesh,
                    &[op],
                    &BTreeMap::new(),
                    52.0,
                    false,
                    &PartFrame::default(),
                    V::default(),
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Mesh(m))
            }
            "groove_ring" => {
                let mut m = mesh(a.first().ok_or("groove_ring needs a mesh")?)?;
                let at_y = num(1, "y", 0.0)?;
                let width = num(2, "width", 0.003)?;
                let depth = num(3, "depth", 0.0012)?;
                let prof = match arg(4, "profile").map(string).transpose()?.unwrap_or("v") {
                    "u" | "U" => GrooveProfileKind::U,
                    "square" => GrooveProfileKind::Square,
                    "bevel" => GrooveProfileKind::Bevel,
                    _ => GrooveProfileKind::V,
                };
                let normal = parse_axis(arg(5, "axis"))?;
                let op = FinishOp::Groove(GrooveOp {
                    target: GrooveTarget::Ring {
                        at_scalar: Some(at_y),
                        at_anchor: None,
                        normal,
                    },
                    width,
                    depth,
                    profile: prof,
                });
                m.local = None;
                m.mesh = finalize_part_mesh(
                    m.mesh,
                    &[op],
                    &BTreeMap::new(),
                    52.0,
                    false,
                    &PartFrame::default(),
                    V::default(),
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Mesh(m))
            }
            "groove_line" => {
                let mut m = mesh(a.first().ok_or("groove_line needs a mesh")?)?;
                let p0 = vec3(arg(1, "p0").ok_or("groove_line needs p0")?)?;
                let p1 = vec3(arg(2, "p1").ok_or("groove_line needs p1")?)?;
                let width = num(3, "width", 0.003)?;
                let depth = num(4, "depth", 0.0012)?;
                let prof = match arg(5, "profile").map(string).transpose()?.unwrap_or("v") {
                    "u" | "U" => GrooveProfileKind::U,
                    "square" => GrooveProfileKind::Square,
                    "bevel" => GrooveProfileKind::Bevel,
                    _ => GrooveProfileKind::V,
                };
                let op = FinishOp::Groove(GrooveOp {
                    target: GrooveTarget::Line {
                        from_pt: Some(p0),
                        from_anchor: None,
                        to_pt: Some(p1),
                        to_anchor: None,
                    },
                    width,
                    depth,
                    profile: prof,
                });
                m.local = None;
                m.mesh = finalize_part_mesh(
                    m.mesh,
                    &[op],
                    &BTreeMap::new(),
                    52.0,
                    false,
                    &PartFrame::default(),
                    V::default(),
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Mesh(m))
            }
            "normals" | "smooth" => {
                let mut m = mesh(a.first().ok_or("normals needs a mesh")?)?;
                let crease = num(1, "crease_deg", if name == "smooth" { 179.5 } else { 52.0 })?;
                m.local = None;
                m.mesh = finalize_part_mesh(
                    m.mesh,
                    &[],
                    &BTreeMap::new(),
                    crease,
                    false,
                    &PartFrame::default(),
                    V::default(),
                )
                .map_err(|e| e.to_string())?;
                Ok(Value::Mesh(m))
            }
            "mat" => {
                let mut m = mesh(a.first().ok_or("mat needs a mesh")?)?;
                let requested = string(arg(1, "name").ok_or("mat needs a material name")?)?;
                let color_v = arg(2, "color").or_else(|| k.get("srgb"));
                let met_v = arg(3, "metallic")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?;
                let rgh_v = arg(4, "roughness")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?;
                let ds = arg(5, "double_sided").map(truth).unwrap_or(false);
                let grain_opt = match arg(6, "grain")
                    .or_else(|| k.get("bump"))
                    .filter(|v| !matches!(v, Value::None))
                {
                    None => None,
                    Some(gv) => {
                        let gk = super::grain::GrainKind::parse(string(gv)?)
                            .map_err(|e| e.to_string())?;
                        let gs = k
                            .get("grain_scale")
                            .or_else(|| k.get("bump_scale"))
                            .filter(|v| !matches!(v, Value::None))
                            .map(number)
                            .transpose()?
                            .unwrap_or_else(|| gk.default_scale());
                        Some((gk, gs))
                    }
                };
                let role = k.get("role").map(string).transpose()?;
                if let Some(r) = role {
                    if r == "bark" {
                        super::branch_join::blend(&mut m.mesh);
                    }
                    if !super::surfaces::valid(r) {
                        return Err(format!("unknown material role {r}"));
                    }
                    if matches!(r, "concrete" | "plaster" | "tile" | "metal" | "rock") {
                        project_local(&mut m);
                    }
                }
                m.mat =
                    self.register_material(requested, color_v, met_v, rgh_v, ds, grain_opt, role)?;
                Ok(Value::Mesh(m))
            }
            "color" => {
                let mut m = mesh(a.first().ok_or("color needs a mesh")?)?;
                let c = arg(1, "color")
                    .or_else(|| k.get("srgb"))
                    .ok_or("color needs a hex string or RGB tuple")?;
                let met_v = arg(2, "metallic")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?;
                let rgh_v = arg(3, "roughness")
                    .filter(|v| !matches!(v, Value::None))
                    .map(number)
                    .transpose()?;
                let ds = arg(4, "double_sided").map(truth).unwrap_or(false);
                m.mat = self.register_material("custom", Some(c), met_v, rgh_v, ds, None, None)?;
                Ok(Value::Mesh(m))
            }
            "tag" => {
                let mut m = mesh(a.first().ok_or("tag needs a mesh")?)?;
                if let Some(v) = arg(1, "deform") {
                    m.deform = match v {
                        Value::None => None,
                        _ => Some(match string(v)? {
                            "cloth" => DeformTag::Cloth,
                            "skin" => DeformTag::Skin,
                            "rigid" => DeformTag::Rigid,
                            _ => return Err("deform must be 'cloth', 'skin', or 'rigid'".into()),
                        }),
                    };
                }
                if let Some(v) = arg(2, "parent_bone") {
                    m.parent_bone = match v {
                        Value::None => None,
                        _ => Some(string(v)?.to_owned()),
                    };
                }
                Ok(Value::Mesh(m))
            }
            "export" | "part" => {
                let pname = string(arg(0, "name").ok_or("export/part needs a part name")?)?;
                let m = mesh(arg(1, "mesh").ok_or("export/part needs a mesh")?)?;
                self.explicit_parts.push((pname.to_owned(), m.clone()));
                Ok(Value::Mesh(m))
            }
            "hide" | "del" => {
                for v in &a {
                    let n = string(v)?;
                    self.globals.remove(n);
                    self.explicit_parts.retain(|(pn, _)| pn != n);
                }
                Ok(Value::None)
            }
            "set_pivot" => {
                let i = usize::from(matches!(a.first(), Some(Value::Mesh(_))));
                let pivot = if let Some(v @ Value::List(_)) = a.get(i) {
                    vec3(v)?
                } else {
                    V(
                        num(i, "x", 0.0)?,
                        num(i + 1, "y", 0.0)?,
                        num(i + 2, "z", 0.0)?,
                    )
                };
                if let Some(Value::Mesh(m)) = a.first() {
                    let mut m = m.clone();
                    m.pivot = Some(pivot);
                    return Ok(Value::Mesh(m));
                }
                self.pivot = Some(pivot);
                Ok(Value::None)
            }
            "surface_hit" => {
                let surface = self
                    .surface
                    .as_ref()
                    .ok_or("surface_hit needs --surface BASE.glb")?;
                let origin = vec3(arg(0, "origin").ok_or("surface_hit needs origin")?)?;
                let dir = vec3(arg(1, "dir").ok_or("surface_hit needs dir")?)?;
                if !origin.a().into_iter().all(f64::is_finite)
                    || !dir.len().is_finite()
                    || dir.len() < 1e-12
                {
                    return Err(
                        "surface_hit needs finite coordinates and a nonzero direction".into(),
                    );
                }
                let (point, normal) = surface
                    .bvh
                    .first_hit(origin, dir.unit(), &surface.points, &surface.faces)
                    .ok_or_else(|| {
                        format!(
                            "surface_hit missed from {:?} along {:?}",
                            origin.a(),
                            dir.a()
                        )
                    })?;
                Ok(Value::List(vec![list3(point), list3(normal)]))
            }
            "set_landmark" => {
                let kname = string(arg(0, "name").ok_or("set_landmark needs name")?)?;
                let pt = vec3(arg(1, "pos").ok_or("set_landmark needs (x,y,z)")?)?;
                self.landmarks.insert(kname.to_owned(), pt);
                Ok(Value::None)
            }
            "set_landmarks" => {
                let Some(Value::Dict(d)) = a.first() else {
                    return Err("set_landmarks expects a dict {\"name\": (x,y,z), ...}".into());
                };
                for (kname, val) in d {
                    self.landmarks.insert(kname.clone(), vec3(val)?);
                }
                Ok(Value::None)
            }
            "humanoid_landmarks" => {
                let h = num(0, "H", 1.75)?;
                let gy = num(1, "ground_y", 0.0)?;
                let mut joints = BTreeMap::new();
                for (kname, p) in [
                    ("pelvis", V(0.0, gy + 0.53 * h, 0.0)),
                    ("spine", V(0.0, gy + 0.62 * h, 0.0)),
                    ("chest", V(0.0, gy + 0.72 * h, 0.0)),
                    ("neck", V(0.0, gy + 0.82 * h, 0.0)),
                    ("head", V(0.0, gy + 0.87 * h, 0.0)),
                    ("shoulder.L", V(0.11 * h, gy + 0.80 * h, 0.0)),
                    ("shoulder.R", V(-0.11 * h, gy + 0.80 * h, 0.0)),
                    ("elbow.L", V(0.19 * h, gy + 0.65 * h, -0.01 * h)),
                    ("elbow.R", V(-0.19 * h, gy + 0.65 * h, -0.01 * h)),
                    ("wrist.L", V(0.24 * h, gy + 0.50 * h, 0.02 * h)),
                    ("wrist.R", V(-0.24 * h, gy + 0.50 * h, 0.02 * h)),
                    ("hip.L", V(0.055 * h, gy + 0.52 * h, 0.0)),
                    ("hip.R", V(-0.055 * h, gy + 0.52 * h, 0.0)),
                    ("knee.L", V(0.06 * h, gy + 0.285 * h, 0.01 * h)),
                    ("knee.R", V(-0.06 * h, gy + 0.285 * h, 0.01 * h)),
                    ("ankle.L", V(0.06 * h, gy + 0.045 * h, -0.01 * h)),
                    ("ankle.R", V(-0.06 * h, gy + 0.045 * h, -0.01 * h)),
                ] {
                    self.landmarks.entry(kname.to_owned()).or_insert(p);
                    joints.insert(kname.to_owned(), list3(p));
                }
                Ok(Value::Dict(joints))
            }
            _ => Err(format!("{name}: built-in without an implementation")),
        }
    }
}

fn equalize_uv_density(parts: &mut [ScriptPart]) {
    let densities: Vec<_> = parts
        .iter()
        .map(|part| {
            let mesh = &part.mesh;
            if mesh.uv.len() != mesh.pos.len() {
                return 0.0;
            }
            let (mut surface, mut chart) = (0.0, 0.0);
            for &tri in &mesh.tris {
                let [a, b, c] = tri.map(|i| mesh.pos[i as usize]);
                let [u, v, w] = tri.map(|i| mesh.uv[i as usize].map(f64::from));
                surface += (b - a).cross(c - a).len();
                chart += ((v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0])).abs();
            }
            if surface > 0.0 {
                (chart / surface).sqrt()
            } else {
                0.0
            }
        })
        .collect();
    // The least dense part already uses its whole atlas cell. Only shrink other charts.
    let target = densities
        .iter()
        .copied()
        .filter(|&d| d > 0.0)
        .fold(f64::INFINITY, f64::min);
    for (part, density) in parts.iter_mut().zip(densities) {
        if density > target {
            let scale = (target / density) as f32;
            for x in part.mesh.uv.iter_mut().flatten() {
                *x = 0.5 + (*x - 0.5) * scale;
            }
        }
    }
}

pub fn eval_script(source: &str) -> R<ScriptScene> {
    eval_with_surface(source, None, &mut BTreeMap::new())
}

pub(super) fn eval_with_surface(
    source: &str,
    surface: Option<&std::path::Path>,
    pivots: &mut BTreeMap<String, V>,
) -> R<ScriptScene> {
    let surface = surface.map(Surface::load).transpose()?;
    let ctx = crate::system::worker_context();
    // A daemon worker, or the main thread on Windows, has too little stack for deep recursion.
    std::thread::scope(|s| {
        let run = move || ctx.run(|| evaluate(source, surface, pivots));
        match std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn_scoped(s, run)?
            .join()
        {
            Ok(scene) => scene,
            // Callers already turn a panic into a job error.
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

fn evaluate(
    source: &str,
    surface: Option<Surface>,
    pivots: &mut BTreeMap<String, V>,
) -> R<ScriptScene> {
    let tokens = match lex(source) {
        Ok(t) => t,
        Err(e) => {
            return crate::fail_hint(e, "Check bracket matching, string quotes, and indentation.");
        }
    };
    let mut parser = AstParser {
        tokens,
        pos: 0,
        nest: 0,
    };
    let stmts = match parser.parse_program() {
        Ok(s) => s,
        Err(e) => {
            return crate::fail_hint(
                e,
                "Use Python-like syntax: `part = box(0.1, 0.2, 0.1) | move(0, 0.1, 0) | mat(\"steel\")`.",
            );
        }
    };
    let mut env = Env {
        equalize_uv_density: false,
        surface,
        globals: BTreeMap::new(),
        var_order: Vec::new(),
        explicit_parts: Vec::new(),
        funcs: BTreeMap::new(),
        materials: BTreeMap::new(),
        pivot: None,
        landmarks: BTreeMap::new(),
        calls: 0,
        did_you_mean: None,
    };
    let mut scopes = Vec::new();
    if let Err(e) = env.exec_block(&stmts, &mut scopes) {
        return crate::fail_heal(
            e,
            env.did_you_mean,
            "Check function names, argument types, and mesh dimensions.",
        );
    }

    let mut parts: Vec<ScriptPart> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for name in &env.var_order {
        if name.starts_with('_') {
            continue;
        }
        if let Some(Value::Mesh(m)) = env.globals.get(name)
            && !m.mesh.is_empty()
            && seen.insert(name.clone())
        {
            if let Some(pivot) = m.pivot {
                pivots.insert(name.clone(), pivot);
            }
            parts.push(ScriptPart {
                name: name.clone(),
                mesh: m.mesh.clone(),
                mat: m.mat.clone(),
                deform: m.deform,
                parent_bone: m.parent_bone.clone(),
            });
        }
    }
    for (name, m) in std::mem::take(&mut env.explicit_parts) {
        if !m.mesh.is_empty() {
            if let Some(pivot) = m.pivot {
                pivots.insert(name.clone(), pivot);
            } else {
                pivots.remove(&name);
            }
            if let Some(pos) = parts.iter().position(|p| p.name == name) {
                parts[pos] = ScriptPart {
                    name,
                    mesh: m.mesh,
                    mat: m.mat,
                    deform: m.deform,
                    parent_bone: m.parent_bone,
                };
            } else {
                parts.push(ScriptPart {
                    name,
                    mesh: m.mesh,
                    mat: m.mat,
                    deform: m.deform,
                    parent_bone: m.parent_bone,
                });
            }
        }
    }

    if env.equalize_uv_density {
        equalize_uv_density(&mut parts);
    }
    if parts.iter().any(|p| p.mat == "stone") && !env.materials.contains_key("stone") {
        let _ = env.register_material("stone", None, None, None, false, None, None);
    }

    Ok(ScriptScene {
        parts,
        materials: env.materials,
        pivot: env.pivot,
        landmarks: env.landmarks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrays_preserve_requested_counts_and_guard_large_allocations() {
        for (expr, count) in [
            ("linear_array(box(1,1,1),513,2,0,0)", 513),
            ("grid_array(box(1,1,1),129,2,2,2)", 258),
            ("radial(box(1,1,1),513,100)", 513),
            (
                "project_rows(box(.1,.1,.1),box(2,2,2),rows=129,count=1)",
                129,
            ),
        ] {
            let scene = eval_script(&format!("row = {expr}")).unwrap();
            assert_eq!(scene.parts[0].mesh.tris.len(), count * 12);
        }
        for expr in [
            "grid_array(box(1,1,1),10000000000,10000000000)",
            "linear_array(box(1,1,1),1000000000)",
            "project_rows(box(1,1,1),box(2,2,2),rows=1,count=1000000000)",
        ] {
            assert!(eval_script(&format!("row = {expr}")).is_err());
        }
    }

    #[test]
    fn box_micro_bevel_matches_json_radius_and_default_stays_sharp() {
        let r = super::super::build::mesh::micro_bevel([0.1, 0.2, 0.3]);
        let micro = eval_script("b = box(.1,.2,.3,bevel=\"micro\")").unwrap();
        let explicit = eval_script(&format!("b = box(.1,.2,.3,bevel={r})")).unwrap();
        let sharp = eval_script("b = box(.1,.2,.3)").unwrap();
        let (m, e) = (&micro.parts[0].mesh, &explicit.parts[0].mesh);
        assert_eq!(m.tris, e.tris);
        assert!(m.pos.iter().zip(&e.pos).all(|(p, q)| p.a() == q.a()));
        assert_eq!(sharp.parts[0].mesh.tris.len(), 12);
        assert!(m.tris.len() > 12);
        assert!(eval_script("b = box(.1,.2,.3,bevel=\"soft\")").is_err());
    }

    #[test]
    fn physical_roles_keep_object_space_uvs_through_moves_and_merges() {
        let m = "mat(\"c\",color=\"#808080\",role=\"concrete\")";
        let s = eval_script(&format!(
            "a = box(1,1,1) | {m}\n\
             b = box(1,1,1) | rot(0,90,0) | move(5,2,-3) | {m}\n\
             c = merge(box(1,1,1) | rot(20,0,0), box(1,1,1) | move(0,4,0)) | {m}"
        ))
        .unwrap();
        let get = |n: &str| &s.parts.iter().find(|p| p.name == n).unwrap().mesh;
        let (a, b, c) = (get("a"), get("b"), get("c"));
        assert_eq!(a.uv, b.uv);
        assert_eq!(a.tris, b.tris);
        assert_eq!([a.uv.clone(), a.uv.clone()].concat(), c.uv);
        // World geometry still moved (rot_y keeps heights, so min y shifts by exactly the move).
        let (ba, bb) = (a.aabb().unwrap(), b.aabb().unwrap());
        assert!((bb.min.1 - ba.min.1 - 2.0).abs() < 1e-9);
        assert!(bb.min.0 > 3.0);
    }

    #[test]
    fn uv_density_follows_strip_and_part_area_without_changing_geometry() {
        let src = "panel = patch([[(x,y,0) for x in [0,1]] for y in [0,.1,1]])\n\
                   inset = panel | scale(.5,.5,.5)";
        let standard = eval_script(src).unwrap();
        let fitted = eval_script(&format!("equalize_uv_density()\n{src}")).unwrap();
        for (a, b) in standard.parts.iter().zip(&fitted.parts) {
            assert_eq!(a.mesh.tris, b.mesh.tris);
            assert!(
                a.mesh
                    .pos
                    .iter()
                    .zip(&b.mesh.pos)
                    .all(|(p, q)| p.a() == q.a())
            );
        }
        assert_eq!(standard.parts[0].mesh.uv[2][1], 0.5);
        assert_eq!(fitted.parts[0].mesh.uv[2][1], 0.1);
        assert_eq!(fitted.parts[1].mesh.uv[0], [0.25, 0.25]);
        assert_eq!(fitted.parts[1].mesh.uv[5], [0.75, 0.75]);
    }

    #[test]
    fn patch_keeps_the_grid_and_wraps_only_the_requested_seam() {
        let scene = eval_script(
            "tile = patch([[(x,y,x*y) for y in range(2)] for x in range(3)])\nwall = patch([[(cos(a),y,sin(a)) for a in [0,1,3,5]] for y in [0,1]], wrap=True)",
        ).unwrap();
        let tile = &scene.parts[0].mesh;
        assert_eq!(tile.tris.len(), 4);
        assert!(tile.nrm.iter().all(|n| n.2 > 0.0));
        let wall = &scene.parts[1].mesh;
        assert_eq!(wall.tris.len(), 8);
        assert_eq!(wall.pos[0].a(), wall.pos[4].a());
        assert_eq!(wall.nrm[0].a(), wall.nrm[4].a());
        assert_eq!([wall.uv[0][0], wall.uv[4][0]], [0., 1.]);
        for bad in [
            "patch([])",
            "patch([[(0,0,0),(0,1,0)],[(1,0,0)]])",
            "patch([[(0,0,0),(1,0,0)],[(2,0,0),(3,0,0)]])",
        ] {
            assert!(eval_script(bad).is_err());
        }
    }

    #[test]
    fn borrowed_reads_and_in_place_append_keep_value_semantics() {
        let scene = eval_script(
            r#"
def grow():
    pts += [9]
    pts += [8]
    return pts

pts = [1, 3]
kept = pts
pts += [pts[-1], len(pts)]
grown = grow()
dims = {"w": pts[3]}
body = box(dims["w"], len(pts) + len(kept), grown[5])
probe = box(body.width, body.height, body.depth)
"#,
        )
        .unwrap();
        for part in &scene.parts {
            let size = part.mesh.aabb().unwrap().size();
            assert!((size - V(2., 6., 8.)).a().iter().all(|d| d.abs() < 1e-9));
        }
        assert_eq!(scene.parts.len(), 2);

        for (src, want) in [
            ("pts = [1]\nx = pts[1]", "line 2: list index 1 out of range"),
            ("n = 1\nx = n.ymax", "line 2: expected a mesh"),
            ("x = nope[0]", "line 1: unknown variable"),
            ("nope += [1]", "line 1: unknown variable"),
            ("x = pi[0]", "line 1: indexing requires a list or dict"),
        ] {
            let err = eval_script(src).err().unwrap().to_string();
            assert!(err.contains(want), "{src:?}: {err}");
        }
    }

    #[test]
    fn endless_recursion_and_deep_nesting_are_errors() {
        let fails = |src: &str| eval_script(src).err().expect("must fail").to_string();
        let direct = fails("def f(n):\n  return f(n+1)\nx = box(f(0),1,1)\n");
        assert!(direct.starts_with("line ") && direct.contains("f: calls nested deeper"));
        let mutual = "def f(n):\n  return g(n)\ndef g(n):\n  return f(n)\nx = box(f(0),1,1)\n";
        assert!(fails(mutual).contains("endless recursion?"));
        let nested = |n| format!("x = box({}1{},1,1)\n", "(".repeat(n), ")".repeat(n));
        assert!(fails(&nested(100_000)).contains("nested deeper"));
        assert!(fails(&format!("x = box({}1,1,1)", "1+".repeat(200_000))).contains("operators"));
        // Recursion within the limit still works, also with a deep expression in each call.
        let deep = format!(
            "def f(n):\n  return 1 if n < 1 else {}f(n-1){}\nx = box(f(198),1,1)\n",
            "(0+".repeat(90),
            ")".repeat(90)
        );
        assert_eq!(eval_script(&deep).unwrap().parts.len(), 1);
        assert!(eval_script(&nested(100)).is_ok());
    }

    #[test]
    fn power_binds_tighter_than_a_sign_on_its_left() {
        for (expr, want) in [
            ("20+(-q**2)", 16.),
            ("20-q**2", 16.),
            ("20+(-q)**2", 24.),
            ("2**-1", 0.5),
            ("-2*-q**2", 8.),
            ("2**3**2", 512.),
            ("30--q**2", 34.),
        ] {
            let scene = eval_script(&format!("q = 2\na = box(1,{expr},1)")).unwrap();
            let size = scene.parts[0].mesh.aabb().unwrap().size();
            assert!((size.1 - want).abs() < 1e-9, "{expr}: {}", size.1);
        }
    }

    #[test]
    fn unknown_names_and_non_finite_sizes_name_the_line() {
        for (src, want, near) in [
            (
                "a = cylinder(1,2)",
                "unknown function \"cylinder\"",
                Some("cyl"),
            ),
            ("a = box(1,1,1) | rotat(0,30,0)", "\"rotat\"", Some("rot")),
            (
                "def leaf(n):\n  return box(n,1,1)\na = leav(1)",
                "\"leav\"",
                Some("leaf"),
            ),
            ("a = box(xyzzy(3),1,1)", "make-model spec", None),
            (
                "a = box(1,1,1,bevell=.05)",
                "unknown argument \"bevell\"",
                Some("bevel"),
            ),
            (
                "a = box(1,1,1) | mat(\"m\",opacity=.2)",
                "\"opacity\"",
                None,
            ),
            (
                "a = extrude(circ(1),.2,bevel=.02)",
                "extrude: unknown argument",
                None,
            ),
            (
                "def f(n):\n  return n\na = box(f(1,m=2),1,1)",
                "f: unknown argument",
                None,
            ),
            ("a = box((-8)**0.5,1,1)", "non-finite", None),
        ] {
            let error = eval_script(src).err().expect(src);
            let error = error.downcast_ref::<crate::HintError>().unwrap();
            assert!(
                error.error.starts_with("line ") && error.error.contains(want),
                "{error}"
            );
            if near.is_some() {
                assert_eq!(error.did_you_mean.as_deref(), near, "{src}");
            }
        }
    }

    #[test]
    fn script_supports_functions_comprehensions_loft_revolve_and_csg_cut() {
        let src = r##"
def ring_pair(r, y):
    return torus(r, 0.008) | move(0, y, 0) | mat("brass")

_cutter = box(0.16, 0.5, 0.3) | move(0, 0.25, 0.15)
skirt = revolve([(0.18, 0.5), (0.20, 0.5), (0.28, 0.0), (0.26, 0.0)], segs=24) | cut(_cutter) | mat("crimson", color="#7a1a14")
blade = loft([(y, diamond2d(0.05 * (1.0 - 0.6 * y), 0.014, fuller=0.0025)) for y in [0.0, 0.5, 0.95]] + [(1.05, circ(0.001, segs=12))]) | mat("steel")
trim = ring_pair(0.19, 0.5)
studs = (sphere(0.006, segs=8, rings=6) | mat("brass")) | project_rows(skirt, 0.08, 0.44, rows=3, spacing=0.06)
humanoid_landmarks(1.75)
"##;
        let scene = eval_script(src).expect("script should evaluate cleanly");
        let names: Vec<&str> = scene.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["skirt", "blade", "trim", "studs"]);
        assert!(scene.parts.iter().all(|p| !p.mesh.tris.is_empty()));
        assert!(scene.landmarks.contains_key("head"));
    }
}
