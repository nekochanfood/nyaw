//! エクスプレッションの構文。Bodymovin が書き出す JavaScript のうち、式、変数、関数、条件分岐、繰り返しを読む。
//! クラス、正規表現、分割代入などは読まずに断る。

/// 式。
#[derive(Debug)]
pub(crate) enum Expr {
    Number(f64),
    Text(String),
    Name(String),
    List(Vec<Expr>),
    Dict(Vec<(String, Expr)>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    /// 代入。2 つ目は、代入の前に掛ける計算（`+=` の `+`）。
    Assign(Box<Expr>, Option<&'static str>, Box<Expr>),
    /// 前置と後置の `++` と `--`。最後は、変える前の値を返すか。
    Step(Box<Expr>, f64, bool),
    Function(Function),
}

#[derive(Debug)]
pub(crate) struct Function {
    pub(crate) params: Vec<String>,
    pub(crate) body: Vec<Statement>,
}

#[derive(Debug)]
pub(crate) enum Statement {
    Expr(Expr),
    Declare(Vec<(String, Option<Expr>)>),
    /// 名前の付いた関数の宣言。同じ並びのほかの文より先に置く。
    Function(String, Function),
    If(Expr, Vec<Statement>, Vec<Statement>),
    Loop {
        test: Option<Expr>,
        step: Option<Expr>,
        body: Vec<Statement>,
        /// 中身を 1 回通してから条件を見る。
        after: bool,
    },
    Block(Vec<Statement>),
    /// 失敗したら 2 つ目を実行する。
    Try(Vec<Statement>, Vec<Statement>),
    Return(Option<Expr>),
    Break,
    Continue,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Name(String),
    Mark(&'static str),
    End,
}

/// 長いものから順に照らす。
const MARKS: [&str; 46] = [
    "===", "!==", "**=", "=>", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=",
    "/=", "%=", "**", "+", "-", "*", "/", "%", "=", "<", ">", "!", "?", ":", ";", ",", ".", "(",
    ")", "[", "]", "{", "}", "~", "&", "|", "^", "`", "#", "@", "\\",
];

/// 入れ子の深さの上限。読むときと評価するときのスタックを使い切らないようにする。
const DEEPEST: usize = 120;

/// 1 つの文の中で、演算、参照、呼び出しをつなげられる数の上限。つながりは入れ子の式になるので、長すぎると、片付けるときの
/// 再帰でスタックを使い切る。
const LONGEST: usize = 2_000;

type Result<T> = std::result::Result<T, String>;

fn tokens(source: &str) -> Result<Vec<(Token, bool)>> {
    let mut out = Vec::new();
    let mut rest = source;
    // 前のトークンとの間に改行がある（文の区切りになる）
    let mut line = false;
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() || c == '\u{3}' {
            line |= matches!(c, '\n' | '\r' | '\u{3}');
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("//") {
            rest = &comment[comment.find(['\n', '\r']).unwrap_or(comment.len())..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            rest = &comment[comment.find("*/").ok_or("閉じていないコメント")? + 2..];
            continue;
        }
        let token = if c.is_ascii_digit()
            || (c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            let mut end = rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(rest.len());
            if rest[end..].starts_with(['e', 'E']) {
                let sign = usize::from(rest[end + 1..].starts_with(['+', '-']));
                let digits = &rest[end + 1 + sign..];
                let len = digits
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(digits.len());
                end += if len > 0 { 1 + sign + len } else { 0 };
            }
            let number = rest[..end].parse().map_err(|_| "読めない数".to_owned())?;
            rest = &rest[end..];
            Token::Number(number)
        } else if c.is_alphabetic() || matches!(c, '_' | '$') {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$'))
                .unwrap_or(rest.len());
            let name = rest[..end].to_owned();
            rest = &rest[end..];
            Token::Name(name)
        } else if matches!(c, '"' | '\'') {
            // 絵文字などは 2 つの `\u` に分けて書かれるので、UTF-16 のまま集める
            let mut units: Vec<u16> = Vec::new();
            let push = |units: &mut Vec<u16>, c: char| {
                units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            };
            let mut chars = rest[1..].char_indices();
            loop {
                let (at, next) = chars.next().ok_or("閉じていない文字列")?;
                if next == c {
                    rest = &rest[1 + at + 1..];
                    break;
                }
                if next != '\\' {
                    push(&mut units, next);
                    continue;
                }
                let kind = chars.next().ok_or("閉じていない文字列")?.1;
                match kind {
                    'n' => push(&mut units, '\n'),
                    'r' => push(&mut units, '\r'),
                    't' => push(&mut units, '\t'),
                    'b' => push(&mut units, '\u{8}'),
                    'f' => push(&mut units, '\u{C}'),
                    'v' => push(&mut units, '\u{B}'),
                    '0' => push(&mut units, '\0'),
                    // 行をまたぐ文字列の、行の終わり
                    '\n' => {}
                    'u' | 'x' => {
                        let wide = kind == 'u' && chars.clone().next().is_some_and(|c| c.1 == '{');
                        let code: String = if wide {
                            let inner = chars.by_ref().skip(1).map(|(_, c)| c);
                            inner.take_while(|c| *c != '}').collect()
                        } else {
                            let len = if kind == 'u' { 4 } else { 2 };
                            chars.by_ref().take(len).map(|(_, c)| c).collect()
                        };
                        let code = u32::from_str_radix(&code, 16).map_err(|e| e.to_string())?;
                        match u16::try_from(code) {
                            Ok(unit) => units.push(unit),
                            Err(_) => {
                                let c = char::from_u32(code).ok_or("読めない文字の番号")?;
                                push(&mut units, c);
                            }
                        }
                    }
                    other => push(&mut units, other),
                }
            }
            Token::Text(String::from_utf16_lossy(&units))
        } else {
            let mark = MARKS
                .iter()
                .find(|m| rest.starts_with(**m))
                .ok_or_else(|| format!("読めない文字「{c}」"))?;
            rest = &rest[mark.len()..];
            Token::Mark(mark)
        };
        out.push((token, std::mem::take(&mut line)));
    }
    out.push((Token::End, true));
    Ok(out)
}

struct Parser {
    tokens: Vec<(Token, bool)>,
    at: usize,
    depth: usize,
    /// 読んでいる文の中でつなげた数。
    links: usize,
}

pub(crate) fn parse(source: &str) -> Result<Vec<Statement>> {
    let mut parser = Parser {
        tokens: tokens(source)?,
        at: 0,
        depth: 0,
        links: 0,
    };
    let mut out = Vec::new();
    while *parser.peek() != Token::End {
        out.extend(parser.statement()?);
    }
    Ok(hoisted(out))
}

/// 関数の宣言を先頭へ動かす（宣言より前の文からも呼べる）。
fn hoisted(mut list: Vec<Statement>) -> Vec<Statement> {
    list.sort_by_key(|s| !matches!(s, Statement::Function(..)));
    list
}

/// 二項演算の結び付きの強さ。大きいほど先に計算する。
fn strength(mark: &str) -> Option<u8> {
    Some(match mark {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" | "===" | "!==" => 3,
        "<" | ">" | "<=" | ">=" => 4,
        "+" | "-" => 5,
        "*" | "/" | "%" => 6,
        "**" => 7,
        _ => return None,
    })
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }

    fn next(&mut self) -> Token {
        let token = self.tokens[self.at].0.clone();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }

    fn is(&self, mark: &str) -> bool {
        matches!(self.peek(), Token::Mark(m) if *m == mark)
    }

    fn eat(&mut self, mark: &str) -> bool {
        let found = self.is(mark);
        if found {
            self.next();
        }
        found
    }

    fn need(&mut self, mark: &str) -> Result<()> {
        match self.eat(mark) {
            true => Ok(()),
            false => Err(format!("「{mark}」がない")),
        }
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Token::Name(n) if n == word);
        if found {
            self.next();
        }
        found
    }

    fn name(&mut self) -> Result<String> {
        match self.next() {
            Token::Name(name) => Ok(name),
            _ => Err("名前がない".into()),
        }
    }

    /// 入れ子を 1 段深くして読む。
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("入れ子が深すぎる".into());
        }
        let out = read(self);
        self.depth -= 1;
        out
    }

    /// 式を 1 つつなげる。
    fn link(&mut self) -> Result<()> {
        self.links += 1;
        match self.links > LONGEST {
            true => Err("式が長すぎる".into()),
            false => Ok(()),
        }
    }

    fn block(&mut self) -> Result<Vec<Statement>> {
        self.need("{")?;
        let mut out = Vec::new();
        while !self.eat("}") {
            if *self.peek() == Token::End {
                return Err("「}」がない".into());
            }
            out.extend(self.statement()?);
        }
        Ok(hoisted(out))
    }

    /// 文を読む。空の文は `None`。
    fn statement(&mut self) -> Result<Option<Statement>> {
        let links = self.links;
        let out = self.deeper(Self::statement_inner);
        self.links = links;
        out
    }

    fn body(&mut self) -> Result<Vec<Statement>> {
        Ok(self.statement()?.into_iter().collect())
    }

    fn statement_inner(&mut self) -> Result<Option<Statement>> {
        if self.eat(";") {
            return Ok(None);
        }
        if self.is("{") {
            return Ok(Some(Statement::Block(self.block()?)));
        }
        if let Token::Name(word) = self.peek().clone() {
            let taken = self.at;
            self.next();
            let done = match word.as_str() {
                "var" | "let" | "const" => self.declare()?,
                "function" if matches!(self.peek(), Token::Name(_)) => {
                    let name = self.name()?;
                    return Ok(Some(Statement::Function(name, self.function()?)));
                }
                "if" => {
                    self.need("(")?;
                    let test = self.expr()?;
                    self.need(")")?;
                    let then = self.body()?;
                    self.eat(";");
                    let other = match self.eat_word("else") {
                        true => self.body()?,
                        false => Vec::new(),
                    };
                    return Ok(Some(Statement::If(test, then, other)));
                }
                "for" => return self.repeat().map(Some),
                "while" => {
                    self.need("(")?;
                    let test = Some(self.expr()?);
                    self.need(")")?;
                    return Ok(Some(Statement::Loop {
                        test,
                        step: None,
                        body: self.body()?,
                        after: false,
                    }));
                }
                "do" => {
                    let body = self.body()?;
                    if !self.eat_word("while") {
                        return Err("do に while がない".into());
                    }
                    Statement::Loop {
                        test: Some(self.expr()?),
                        step: None,
                        body,
                        after: true,
                    }
                }
                "try" => {
                    let body = self.block()?;
                    let mut other = Vec::new();
                    if self.eat_word("catch") {
                        if self.eat("(") {
                            self.name()?;
                            self.need(")")?;
                        }
                        other = self.block()?;
                    }
                    if self.eat_word("finally") {
                        return Err("finally".into());
                    }
                    return Ok(Some(Statement::Try(body, other)));
                }
                "return" => {
                    let ends = self.is(";") || self.is("}") || self.tokens[self.at].1;
                    Statement::Return(if ends { None } else { Some(self.expr()?) })
                }
                "break" => Statement::Break,
                "continue" => Statement::Continue,
                "switch" | "class" | "throw" | "with" | "import" | "export" | "async" => {
                    return Err(format!("構文 {word}"));
                }
                _ => {
                    self.at = taken;
                    Statement::Expr(self.expr()?)
                }
            };
            self.end()?;
            return Ok(Some(done));
        }
        let expr = self.expr()?;
        self.end()?;
        Ok(Some(Statement::Expr(expr)))
    }

    /// 文の終わり。セミコロンか、改行か、ブロックの終わり。
    fn end(&mut self) -> Result<()> {
        if self.eat(";") || self.is("}") || self.tokens[self.at].1 {
            return Ok(());
        }
        Err("文の区切りがない".into())
    }

    fn declare(&mut self) -> Result<Statement> {
        let mut list = Vec::new();
        loop {
            let name = self.name()?;
            let value = match self.eat("=") {
                true => Some(self.assign()?),
                false => None,
            };
            list.push((name, value));
            if !self.eat(",") {
                return Ok(Statement::Declare(list));
            }
        }
    }

    fn repeat(&mut self) -> Result<Statement> {
        self.need("(")?;
        let first = match self.peek() {
            Token::Mark(";") => None,
            Token::Name(n) if matches!(n.as_str(), "var" | "let" | "const") => {
                self.next();
                Some(self.declare()?)
            }
            _ => Some(Statement::Expr(self.expr()?)),
        };
        self.need(";")?;
        let test = if self.is(";") {
            None
        } else {
            Some(self.expr()?)
        };
        self.need(";")?;
        let step = if self.is(")") {
            None
        } else {
            Some(self.expr()?)
        };
        self.need(")")?;
        let body = self.body()?;
        let repeat = Statement::Loop {
            test,
            step,
            body,
            after: false,
        };
        Ok(Statement::Block(
            first.into_iter().chain([repeat]).collect(),
        ))
    }

    fn function(&mut self) -> Result<Function> {
        self.need("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            params.push(self.name()?);
            if !self.is(")") {
                self.need(",")?;
            }
        }
        Ok(Function {
            params,
            body: self.block()?,
        })
    }

    /// カンマで区切った式。値は最後のもの。
    fn expr(&mut self) -> Result<Expr> {
        let mut out = self.assign()?;
        while self.eat(",") {
            self.link()?;
            out = Expr::Binary(",", Box::new(out), Box::new(self.assign()?));
        }
        Ok(out)
    }

    fn assign(&mut self) -> Result<Expr> {
        self.deeper(Self::assign_inner)
    }

    fn assign_inner(&mut self) -> Result<Expr> {
        if let Some(arrow) = self.arrow()? {
            return Ok(arrow);
        }
        let left = self.binary(0)?;
        if self.eat("?") {
            let yes = self.assign()?;
            self.need(":")?;
            let no = self.assign()?;
            return Ok(Expr::Choose(Box::new(left), Box::new(yes), Box::new(no)));
        }
        let how = match self.peek() {
            Token::Mark("=") => None,
            Token::Mark("+=") => Some("+"),
            Token::Mark("-=") => Some("-"),
            Token::Mark("*=") => Some("*"),
            Token::Mark("/=") => Some("/"),
            Token::Mark("%=") => Some("%"),
            Token::Mark("**=") => Some("**"),
            _ => return Ok(left),
        };
        self.next();
        if !matches!(left, Expr::Name(_) | Expr::Index(..) | Expr::Member(..)) {
            return Err("代入できない式".into());
        }
        Ok(Expr::Assign(Box::new(left), how, Box::new(self.assign()?)))
    }

    /// 矢印の関数。違えば何も読まない。
    fn arrow(&mut self) -> Result<Option<Expr>> {
        let from = self.at;
        let mut params = Vec::new();
        if self.eat("(") {
            while let Token::Name(name) = self.peek().clone() {
                self.next();
                params.push(name);
                if !self.eat(",") {
                    break;
                }
            }
            if !self.eat(")") {
                self.at = from;
                return Ok(None);
            }
        } else if let Token::Name(name) = self.peek().clone() {
            self.next();
            params.push(name);
        }
        if self.at == from || !self.eat("=>") {
            self.at = from;
            return Ok(None);
        }
        let body = match self.is("{") {
            true => self.block()?,
            false => vec![Statement::Return(Some(self.assign()?))],
        };
        Ok(Some(Expr::Function(Function { params, body })))
    }

    fn binary(&mut self, weakest: u8) -> Result<Expr> {
        let mut left = self.unary()?;
        while let Token::Mark(mark) = *self.peek() {
            let Some(own) = strength(mark).filter(|s| *s > weakest) else {
                break;
            };
            self.next();
            self.link()?;
            // べき乗だけは、右から先に計算する
            let right = self.binary(if mark == "**" { own - 1 } else { own })?;
            left = Expr::Binary(mark, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        self.deeper(Self::unary_inner)
    }

    fn unary_inner(&mut self) -> Result<Expr> {
        for mark in ["-", "+", "!"] {
            if self.eat(mark) {
                return Ok(Expr::Unary(mark, Box::new(self.unary()?)));
            }
        }
        for (mark, by) in [("++", 1.), ("--", -1.)] {
            if self.eat(mark) {
                return Ok(Expr::Step(Box::new(self.unary()?), by, false));
            }
        }
        if self.eat_word("typeof") {
            return Ok(Expr::Unary("typeof", Box::new(self.unary()?)));
        }
        if self.eat_word("new") {
            return Err("構文 new".into());
        }
        let mut out = self.atom()?;
        loop {
            if self.eat(".") {
                out = Expr::Member(Box::new(out), self.name()?);
            } else if self.eat("[") {
                out = Expr::Index(Box::new(out), Box::new(self.expr()?));
                self.need("]")?;
            } else if self.eat("(") {
                let mut args = Vec::new();
                while !self.eat(")") {
                    args.push(self.assign()?);
                    if !self.is(")") {
                        self.need(",")?;
                    }
                }
                out = Expr::Call(Box::new(out), args);
            } else if self.is("++") || self.is("--") {
                let by = if self.is("++") { 1. } else { -1. };
                self.next();
                out = Expr::Step(Box::new(out), by, true);
            } else {
                return Ok(out);
            }
            self.link()?;
        }
    }

    fn atom(&mut self) -> Result<Expr> {
        Ok(match self.next() {
            Token::Number(n) => Expr::Number(n),
            Token::Text(t) => Expr::Text(t),
            Token::Name(n) if n == "function" => {
                if matches!(self.peek(), Token::Name(_)) {
                    self.next();
                }
                Expr::Function(self.function()?)
            }
            Token::Name(n) => Expr::Name(n),
            Token::Mark("(") => {
                let inner = self.expr()?;
                self.need(")")?;
                inner
            }
            Token::Mark("[") => {
                let mut list = Vec::new();
                while !self.eat("]") {
                    list.push(self.assign()?);
                    if !self.is("]") {
                        self.need(",")?;
                    }
                }
                Expr::List(list)
            }
            Token::Mark("{") => {
                let mut dict = Vec::new();
                while !self.eat("}") {
                    let key = match self.next() {
                        Token::Name(n) | Token::Text(n) => n,
                        _ => return Err("読めないオブジェクト".into()),
                    };
                    self.need(":")?;
                    dict.push((key, self.assign()?));
                    if !self.is("}") {
                        self.need(",")?;
                    }
                }
                Expr::Dict(dict)
            }
            Token::Mark(mark) => return Err(format!("ここに書けない「{mark}」")),
            Token::End => return Err("途中で終わっている".into()),
        })
    }
}
