# Job scripts

A request can be written as JSON or as a job script. Both are first-class inputs for every op. A script evaluates to exactly the JSON request, and from there validation, `--dry-run`, the daemon and the reply are the same. Only one thing differs: an error that names a request path also names the script line that built the value there.

## Which form a file is
- A job file or stdin (`-`) whose first non-whitespace byte, after an optional UTF-8 BOM, is `{` is JSON. Anything else is a script. The `.ff` extension is the convention, but the first byte decides. CRLF is accepted.
- `formframe tool script JOB` prints the request a job gives as compact JSON. It reads either form. Byte sizes go to stderr. `formframe tool script JOB --script` prints the request as script text.
- `formframe tool template <name> --script` prints any template as a script.
- Printed script text is compact: lines wrap at about 100 columns without indentation. A dict, list or 12+ byte string that occurs 3 or more times is printed once as a variable `_N` when that saves bytes.
- Measured: a flat request is about the same size in both forms. A request with derived or repeated values (per-frame keys, copied actors, shared times) is several times smaller as a script.

## Result
The request is the value of the last expression statement run outside a function. It must be a dict.

## Values and constructors
- Numbers, strings (`'…'`, `"…"`, f-strings `f"{mark}+0.8s"` and `f"{x:.2f}"`), `True False None`, and their JSON spellings `true false null`.
- Lists. Tuples become arrays.
- `dict(k=v, …)` and `{"k": v}` both build objects.
- Every op name is a constructor that takes keyword arguments: `shot(fps=30)` gives `{"op":"shot","fps":30}`. A hyphen in an op name becomes `_`, so `clip_edit(...)` gives `"op":"clip-edit"`.
- The script layer does not check field names. Validation rejects unknown fields as it does for JSON.

## Supported constructs
- `#` comments.
- Assignment, `a, b = …` (also `a, b = b, a`), `return a, b`, and `+= -= *= /=`.
- `+ - * / // % **`, `== != < <= > >=` (no chains), `and or` (which return an operand, as in Python), `not`, and `x if c else y`.
- Indexing `a[i]`, `a[-1]`, `d["k"]`, `s[i]`.
- `for` (unpacking allowed), `if/elif/else`, list comprehensions `[e for v in xs if c]`.
- `def` at the top level, with defaults (evaluated once, at `def`) and keyword arguments, and `return`. A function sees its own names and the globals.
- `+` joins strings and lists.

## Builtins
- Math: `sin cos tan asin acos atan atan2 sqrt abs min max floor ceil round pow exp log radians degrees`, and the constants `pi tau`.
- Lists: `range len sum enumerate zip`.
- Blending: `lerp(a,b,t) clamp(x,lo,hi) smoothstep(a,b,x)`.
- Conversion: `str int float`.

There is no file access, import, environment, clock or randomness: the same text always gives the same request.

## Errors and limits
- A script error is one line, `script line N: <what>`, and nothing runs. One error has no line: `script: the evaluation stopped unexpectedly (out of memory or stack?)`.
- An unsupported construct is named: `import`, `class`, `while`, `lambda`, `try`, `break`, `is` and the other keywords not listed above; slicing; `in`; method calls such as `xs.append(v)` (write `xs += [v]`); item assignment `d["k"] = v`; a `def` inside a `def`; `+=` on a global inside a `def`, or on a list or dict parameter; `*args`/`**kwargs` in a call (in a `def` header it fails as `expected a name, got '*'`); dict comprehensions; triple-quoted and `r""` strings; `\` line continuation outside brackets; `"a"*3` and `[0]*3`.
- A math domain error or a non-finite number is an error. No value is ever clamped or rounded.
- Limits: 20,000,000 evaluation steps (reading a variable, joining lists or strings and `range` count the size they copy or make), 200 nested calls, 200 levels of expression nesting, 101 levels of brackets or request nesting (as the JSON reader), and the 4 MiB request cap on the evaluated request.
- A request error such as `shot.actors[0]: unknown field 'x'` ends in `(script line N)`: for a scalar value the line that wrote it, else the line that built the closest enclosing object or array. A reply with several errors (`2 errors:\n- …`) carries no line.

## Differences from Python
- Syntax also accepted: `;` between statements, `pass`, one-line blocks `if c: x = 1`, unary `+`/`-`, `(a, b) = …` and a trailing comma, `F"…"`, `.5` and `1e3`, escapes `\n \t \xNN \uNNNN \UNNNNNNNN` and octal (an unknown escape keeps its backslash; `\N{}` is an error). A tab counts as 4 columns.
- f-strings: `{{ }}` for braces; the only format spec is `:.Nf`, N ≤ 100.
- `for` and comprehensions iterate lists only (not strings or dicts); a comprehension has one `for`, and its variable stays inside it, while a `for` variable outlives the loop.
- `==` compares lists and dicts deeply, and `True == 1` holds. `<` also compares strings.
- Functions are not values (`f = sin` is an unknown name). A `def` shadows a builtin or op constructor of the same name. Recursion works. `return` without a value, or no `return`, gives `None`; `return` outside a `def` is an error. Calls check missing, extra and duplicate arguments.
- Builtins take no keyword arguments: `round(x[, n])` (n −308..308), `log(x[, base])`, `range` 1–3 args, `enumerate(xs[, start])`, `min`/`max` of one list or several values, `zip` of 1+ lists, `len` of a string, list or dict. Whole-number arguments (indexes, `range`, `round`, `enumerate`) are at most 9e15. `int("3.5")` and `smoothstep` with equal edges are errors.
- Op constructors take keyword arguments only, and no `op=`; registered extension ops are constructors too. Dict keys are strings.
- One number type, a 64-bit float, which is the JSON number. Whole numbers print without `.0` (`str(10/2)` and `f"{10/2}"` give `"5"`). Numbers never print in exponent form (`str(1e21)` gives 22 digits). Integers beyond 2**53 lose precision. `-0` becomes `0` in the request and in `str()`.
- Values are copied, never shared: after `b = a`, changing `b` with `+=` leaves `a` as it was.

## Examples
```python
shot(model="actor.glb", output="hero.png", frame=0, width=1280, height=720,
     camera=dict(pos=[0, 1.6, 4.5], target=[0, 1.1, 0], fov_deg=40))
```
```python
fps = 30
def swing(f, amp, phase=0):
    return amp * sin(tau * f / fps + phase)
keys = [dict(frame=f, bone_rot_deg={"upperarm.L": [0, 0, 70 + swing(f, 25)]}) for f in range(120)]
clip_edit(model="actor.glb", clip="Wave", output="wave.glb", fps=fps, frames=120, keyposes=keys)
```
