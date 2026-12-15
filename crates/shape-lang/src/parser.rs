//! Recursive-descent parser: tokens in, statements out.

use crate::lexer::{Tok, Token};
use crate::ScriptError;

/// 1-based (line, column) of a token.
pub(crate) type Pos = (usize, usize);

/// An expression with the position errors about it should point at.
#[derive(Debug)]
pub(crate) struct Node {
    pub kind: Expr,
    pub pos: Pos,
}

#[derive(Debug)]
pub(crate) enum Expr {
    Num(f64),
    Str(String),
    List(Vec<Node>),
    Var(String),
    Neg(Box<Node>),
    Bin(&'static str, Box<Node>, Box<Node>),
    Call(String, Vec<Arg>),
    Method(Box<Node>, String, Vec<Arg>),
}

/// A call argument, positional or `name: value`.
#[derive(Debug)]
pub(crate) struct Arg {
    pub name: Option<String>,
    pub value: Node,
    pub pos: Pos,
}

#[derive(Debug)]
pub(crate) enum Stmt {
    /// Compound assignments are already rewritten to `name = name op value`.
    Assign {
        name: String,
        value: Node,
        pos: Pos,
    },
    Units(String, Pos),
    Show(Vec<Node>),
    Print(Vec<Node>),
}

const MAX_DEPTH: usize = 150;
const KEYWORDS: [&str; 3] = ["units", "show", "print"];
const ASSIGN_OPS: [(&str, &str); 6] = [("=", ""), ("+=", "+"), ("-=", "-"), ("*=", "*"), ("/=", "/"), ("&=", "&")];

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

/// Parses a whole script.
pub(crate) fn parse(tokens: Vec<Token>) -> Result<Vec<Stmt>, ScriptError> {
    let mut p = Parser { tokens, at: 0, depth: 0 };
    let mut stmts = Vec::new();
    while *p.peek() != Tok::Eof {
        stmts.push(p.statement()?);
        if *p.peek() != Tok::Eof {
            p.expect_tok(Tok::Newline, "end of line")?;
        }
    }
    Ok(stmts)
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.at].tok
    }

    fn pos(&self) -> Pos {
        (self.tokens[self.at].line, self.tokens[self.at].col)
    }

    fn next(&mut self) -> Tok {
        let tok = self.tokens[self.at].tok.clone();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        tok
    }

    fn fail<T>(&self, expected: &str) -> Result<T, ScriptError> {
        let (line, col) = self.pos();
        let message = format!("expected {expected} but found {}", self.peek().describe());
        Err(ScriptError { line, col, message })
    }

    fn eat(&mut self, op: &str) -> bool {
        let hit = matches!(self.peek(), Tok::Op(o) if *o == op);
        if hit {
            self.next();
        }
        hit
    }

    fn expect_tok(&mut self, tok: Tok, expected: &str) -> Result<(), ScriptError> {
        if *self.peek() != tok {
            return self.fail(expected);
        }
        self.next();
        Ok(())
    }

    fn ident(&mut self, expected: &str) -> Result<String, ScriptError> {
        match self.peek().clone() {
            Tok::Ident(name) => {
                self.next();
                Ok(name)
            }
            _ => self.fail(expected),
        }
    }

    fn statement(&mut self) -> Result<Stmt, ScriptError> {
        let pos = self.pos();
        let name = self.ident("a statement (assignment, units, show or print)")?;
        let assign = match self.peek() {
            Tok::Op(op) => ASSIGN_OPS.iter().find(|(a, _)| a == op).map(|(_, b)| *b),
            _ => None,
        };
        if let Some(op) = assign {
            if KEYWORDS.contains(&name.as_str()) {
                let message = format!("'{name}' is a reserved word and cannot be a variable name");
                return Err(ScriptError { line: pos.0, col: pos.1, message });
            }
            let op_pos = self.pos();
            self.next();
            let mut value = self.expr()?;
            if !op.is_empty() {
                let target = Node { kind: Expr::Var(name.clone()), pos };
                let kind = Expr::Bin(op, Box::new(target), Box::new(value));
                value = Node { kind, pos: op_pos };
            }
            return Ok(Stmt::Assign { name, value, pos });
        }
        match name.as_str() {
            "units" => {
                let unit_pos = self.pos();
                Ok(Stmt::Units(self.ident("a unit (mm, cm, m or in)")?, unit_pos))
            }
            "show" => Ok(Stmt::Show(self.expr_list()?)),
            "print" => Ok(Stmt::Print(self.expr_list()?)),
            _ => self.fail(&format!("'=' after '{name}'")),
        }
    }

    fn expr_list(&mut self) -> Result<Vec<Node>, ScriptError> {
        let mut items = vec![self.expr()?];
        while self.eat(",") {
            items.push(self.expr()?);
        }
        Ok(items)
    }

    /// Guards the stack against absurdly nested input.
    fn enter(&mut self) -> Result<(), ScriptError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            let (line, col) = self.pos();
            let message = "expression is nested too deeply".to_string();
            return Err(ScriptError { line, col, message });
        }
        Ok(())
    }

    /// Lowest precedence: `&`, then `+ -`, then `* /`.
    fn expr(&mut self) -> Result<Node, ScriptError> {
        self.enter()?;
        let node = self.binary(0)?;
        self.depth -= 1;
        Ok(node)
    }

    fn binary(&mut self, level: usize) -> Result<Node, ScriptError> {
        const LEVELS: [&[&str]; 3] = [&["&"], &["+", "-"], &["*", "/"]];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        loop {
            let pos = self.pos();
            let op = match self.peek() {
                Tok::Op(op) if LEVELS[level].contains(op) => *op,
                _ => return Ok(left),
            };
            self.next();
            let right = self.binary(level + 1)?;
            left = Node { kind: Expr::Bin(op, Box::new(left), Box::new(right)), pos };
        }
    }

    fn unary(&mut self) -> Result<Node, ScriptError> {
        let pos = self.pos();
        if !self.eat("-") {
            return self.postfix();
        }
        self.enter()?;
        let inner = self.unary()?;
        self.depth -= 1;
        Ok(Node { kind: Expr::Neg(Box::new(inner)), pos })
    }

    fn postfix(&mut self) -> Result<Node, ScriptError> {
        let mut node = self.primary()?;
        while self.eat(".") {
            let pos = self.pos();
            let name = self.ident("a method name after '.'")?;
            if !self.eat("(") {
                return self.fail(&format!("'(' after method name '{name}'"));
            }
            let args = self.args()?;
            node = Node { kind: Expr::Method(Box::new(node), name, args), pos };
        }
        Ok(node)
    }

    fn primary(&mut self) -> Result<Node, ScriptError> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Num(n) => Expr::Num(n),
            Tok::Str(s) => Expr::Str(s),
            Tok::Ident(name) => {
                self.next();
                let kind = if self.eat("(") { Expr::Call(name, self.args()?) } else { Expr::Var(name) };
                return Ok(Node { kind, pos });
            }
            Tok::Op("(") => {
                self.next();
                let inner = self.expr()?;
                if !self.eat(")") {
                    return self.fail("')'");
                }
                return Ok(inner);
            }
            Tok::Op("[") => {
                self.next();
                let mut items = Vec::new();
                while !self.eat("]") {
                    if !items.is_empty() && !self.eat(",") {
                        return self.fail("',' or ']'");
                    }
                    items.push(self.expr()?);
                }
                return Ok(Node { kind: Expr::List(items), pos });
            }
            _ => return self.fail("a value"),
        };
        self.next();
        Ok(Node { kind, pos })
    }

    /// Parses call arguments after the opening parenthesis, through `)`.
    fn args(&mut self) -> Result<Vec<Arg>, ScriptError> {
        let mut args = Vec::new();
        while !self.eat(")") {
            if !args.is_empty() && !self.eat(",") {
                return self.fail("',' or ')'");
            }
            let pos = self.pos();
            let named = matches!(self.peek(), Tok::Ident(_)) && self.tokens[self.at + 1].tok == Tok::Op(":");
            let name = if named { Some(self.ident("a name")?) } else { None };
            if named {
                self.next();
            }
            args.push(Arg { name, value: self.expr()?, pos });
        }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn sexp(n: &Node) -> String {
        let args = |args: &[Arg]| -> String {
            let one = |a: &Arg| match &a.name {
                Some(name) => format!(" {name}:{}", sexp(&a.value)),
                None => format!(" {}", sexp(&a.value)),
            };
            args.iter().map(one).collect()
        };
        match &n.kind {
            Expr::Num(x) => format!("{x}"),
            Expr::Str(s) => format!("{s:?}"),
            Expr::Var(v) => v.clone(),
            Expr::List(items) => {
                format!("[{}]", items.iter().map(sexp).collect::<Vec<_>>().join(" "))
            }
            Expr::Neg(inner) => format!("(neg {})", sexp(inner)),
            Expr::Bin(op, l, r) => format!("({op} {} {})", sexp(l), sexp(r)),
            Expr::Call(name, a) => format!("({name}{})", args(a)),
            Expr::Method(recv, name, a) => format!("(.{name} {}{})", sexp(recv), args(a)),
        }
    }

    fn program(src: &str) -> Vec<String> {
        let one = |s: &Stmt| match s {
            Stmt::Assign { name, value, .. } => format!("{name} = {}", sexp(value)),
            Stmt::Units(unit, _) => format!("units {unit}"),
            Stmt::Show(items) => format!("show {}", items.iter().map(sexp).collect::<Vec<_>>().join(", ")),
            Stmt::Print(items) => format!("print {}", items.iter().map(sexp).collect::<Vec<_>>().join(", ")),
        };
        parse(lex(src).unwrap()).unwrap().iter().map(one).collect()
    }

    fn failure(src: &str) -> String {
        lex(src).and_then(parse).unwrap_err().to_string()
    }

    #[test]
    fn precedence_and_unary() {
        assert_eq!(program("a = 1 + 2 * 3 - -4 / (5 - 6)"), ["a = (- (+ 1 (* 2 3)) (/ (neg 4) (- 5 6)))"]);
        assert_eq!(program("a = b + c & d - e"), ["a = (& (+ b c) (- d e))"]);
        assert_eq!(program("a = 1e-3 + 2.5E2 + 12"), ["a = (+ (+ 0.001 250) 12)"]);
    }

    #[test]
    fn calls_methods_and_lists() {
        assert_eq!(
            program("h = cylinder(r: 3, h: 20, segments: 96).move(10, 0, 0).rotate(z: 45)"),
            ["h = (.rotate (.move (cylinder r:3 h:20 segments:96) 10 0 0) z:45)"]
        );
        assert_eq!(program("p = prism([[0,0], [10,0], [5,8]], 2)"), ["p = (prism [[0 0] [10 0] [5 8]] 2)"]);
        assert_eq!(program("c = b.color(\"#ff8800\")"), ["c = (.color b \"#ff8800\")"]);
        assert_eq!(program("e = []"), ["e = []"]);
    }

    #[test]
    fn statements_and_compound_assignment() {
        let src = "# comment\nunits cm\n\na -= b  # trailing\na &= c + d\nshow a, b\nprint volume(a), 2\n";
        assert_eq!(program(src), ["units cm", "a = (- a b)", "a = (& a (+ c d))", "show a, b", "print (volume a), 2"]);
    }

    #[test]
    fn line_continuation() {
        assert_eq!(program("a = box(1,\n  2,\n\n  3)\nb = [1,\n 2]"), ["a = (box 1 2 3)", "b = [1 2]"]);
        assert_eq!(program("a = b +\n  c -\n  # note\n  d\nshow a"), ["a = (- (+ b c) d)", "show a"]);
    }

    #[test]
    fn positions_point_at_tokens() {
        let stmts = parse(lex("a = 1\nbb = a + foo(2)").unwrap()).unwrap();
        let Stmt::Assign { value, pos, .. } = &stmts[1] else { panic!() };
        assert_eq!((*pos, value.pos), ((2, 1), (2, 8)));
        let Expr::Bin(_, _, right) = &value.kind else { panic!() };
        assert_eq!(right.pos, (2, 10));
    }

    #[test]
    fn syntax_errors() {
        assert_eq!(failure("a = "), "line 1, col 5: expected a value but found end of line");
        assert_eq!(failure("a = 1 +\n"), "line 1, col 8: expected a value but found end of script");
        assert_eq!(failure("a = 1 2"), "line 1, col 7: expected end of line but found number 2");
        assert_eq!(failure("box(1)"), "line 1, col 4: expected '=' after 'box' but found '('");
        assert_eq!(failure("a = box(1, 2\nb = 3"), "line 1, col 8: '(' is never closed");
        assert_eq!(failure("a = b.(1)"), "line 1, col 7: expected a method name after '.' but found '('");
        assert_eq!(
            failure("a = b.move"),
            "line 1, col 11: expected '(' after method name 'move' but found end of line"
        );
        assert_eq!(failure("a = \"abc"), "line 1, col 5: string is missing its closing '\"'");
        assert_eq!(failure("a = 3 $ 4"), "line 1, col 7: unexpected character '$'");
        assert_eq!(failure("a = 1e999"), "line 1, col 5: number '1e999' is out of range");
        assert_eq!(failure("show = 1"), "line 1, col 1: 'show' is a reserved word and cannot be a variable name");
        assert_eq!(failure("units 5"), "line 1, col 7: expected a unit (mm, cm, m or in) but found number 5");
        assert_eq!(failure("a = (1"), "line 1, col 5: '(' is never closed");
        assert_eq!(failure("a = 1)"), "line 1, col 6: expected end of line but found ')'");
        assert_eq!(failure(&format!("a = {}1", "-".repeat(5000))), "line 1, col 155: expression is nested too deeply");
        assert_eq!(
            failure("= 3"),
            "line 1, col 1: expected a statement (assignment, units, show or print) but found '='"
        );
    }
}
