//! 数据库公式（Formula）词法分析器、递归下降 AST 解析器与安全沙箱求值器

use super::{DbProperty, PropertyValue, format_timestamp_date, parse_iso_date_days};
use crate::id::Id;
use crate::error::{CoreError, CoreResult};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum FormulaVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
}

impl FormulaVal {
    fn as_bool(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Num(n) => *n != 0.0,
            Self::Str(s) => !s.is_empty(),
        }
    }

    fn as_num(&self) -> f64 {
        match self {
            Self::Null => 0.0,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Num(n) => *n,
            Self::Str(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        }
    }

    fn as_str(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => {
                if n.fract().abs() < 1e-9 {
                    format!("{:.0}", n)
                } else {
                    format!("{:.2}", n)
                }
            }
            Self::Str(s) => s.clone(),
        }
    }

    fn into_property_value(self) -> PropertyValue {
        match self {
            Self::Null => PropertyValue::Empty,
            Self::Bool(value) => PropertyValue::Checkbox { value },
            Self::Num(value) => PropertyValue::Number { value },
            Self::Str(value) => PropertyValue::Text { value },
        }
    }
}


#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Str(String),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    LParen,
    RParen,
    Comma,
}

fn tokenize(src: &str) -> CoreResult<Vec<Token>> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                }
                s.push(chars[i]);
                i += 1;
            }
            if i >= chars.len() {
                return Err(CoreError::InvalidInput("unterminated string".into()));
            }
            i += 1;
            out.push(Token::Str(s));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let raw: String = chars[start..i].iter().collect();
            let num: f64 = raw
                .parse()
                .map_err(|_| CoreError::InvalidInput(format!("invalid number: {raw}")))?;
            out.push(Token::Num(num));
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            out.push(Token::Ident(ident));
            continue;
        }
        let next = chars.get(i + 1).copied();
        match (ch, next) {
            ('=', Some('=')) => {
                out.push(Token::EqEq);
                i += 2;
            }
            ('!', Some('=')) => {
                out.push(Token::NotEq);
                i += 2;
            }
            ('<', Some('=')) => {
                out.push(Token::Le);
                i += 2;
            }
            ('>', Some('=')) => {
                out.push(Token::Ge);
                i += 2;
            }
            ('&', Some('&')) => {
                out.push(Token::AndAnd);
                i += 2;
            }
            ('|', Some('|')) => {
                out.push(Token::OrOr);
                i += 2;
            }
            ('+', _) => {
                out.push(Token::Plus);
                i += 1;
            }
            ('-', _) => {
                out.push(Token::Minus);
                i += 1;
            }
            ('*', _) => {
                out.push(Token::Star);
                i += 1;
            }
            ('/', _) => {
                out.push(Token::Slash);
                i += 1;
            }
            ('%', _) => {
                out.push(Token::Percent);
                i += 1;
            }
            ('<', _) => {
                out.push(Token::Lt);
                i += 1;
            }
            ('>', _) => {
                out.push(Token::Gt);
                i += 1;
            }
            ('!', _) => {
                out.push(Token::Bang);
                i += 1;
            }
            ('(', _) => {
                out.push(Token::LParen);
                i += 1;
            }
            (')', _) => {
                out.push(Token::RParen);
                i += 1;
            }
            (',', _) => {
                out.push(Token::Comma);
                i += 1;
            }
            _ => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected char in formula: {ch}"
                )));
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
enum Expr {
    Lit(FormulaVal),
    Unary {
        op: Token,
        expr: Box<Expr>,
    },
    Binary {
        op: Token,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn parse_or(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Token::OrOr)) {
            let op = self.next().unwrap_or(Token::OrOr);
            let right = self.parse_and()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_cmp()?;
        while matches!(self.peek(), Some(Token::AndAnd)) {
            let op = self.next().unwrap_or(Token::AndAnd);
            let right = self.parse_cmp()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_cmp(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_add()?;
        while matches!(
            self.peek(),
            Some(Token::EqEq | Token::NotEq | Token::Lt | Token::Le | Token::Gt | Token::Ge)
        ) {
            let op = self.next().unwrap_or(Token::EqEq);
            let right = self.parse_add()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_mul()?;
        while matches!(self.peek(), Some(Token::Plus | Token::Minus)) {
            let op = self.next().unwrap_or(Token::Plus);
            let right = self.parse_mul()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_unary()?;
        while matches!(self.peek(), Some(Token::Star | Token::Slash | Token::Percent)) {
            let op = self.next().unwrap_or(Token::Star);
            let right = self.parse_unary()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> CoreResult<Expr> {
        if matches!(self.peek(), Some(Token::Minus | Token::Bang)) {
            let op = self.next().unwrap_or(Token::Minus);
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op,
                expr: Box::new(expr),
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> CoreResult<Expr> {
        let Some(tok) = self.next() else {
            return Err(CoreError::InvalidInput("unexpected end of formula".into()));
        };
        match tok {
            Token::Num(n) => Ok(Expr::Lit(FormulaVal::Num(n))),
            Token::Str(s) => Ok(Expr::Lit(FormulaVal::Str(s))),
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    let _ = self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        loop {
                            args.push(self.parse_or()?);
                            if matches!(self.peek(), Some(Token::Comma)) {
                                let _ = self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.next(), Some(Token::RParen)) {
                        return Err(CoreError::InvalidInput("expected ')'".into()));
                    }
                    Ok(Expr::Call { name, args })
                } else if name.eq_ignore_ascii_case("true") {
                    Ok(Expr::Lit(FormulaVal::Bool(true)))
                } else if name.eq_ignore_ascii_case("false") {
                    Ok(Expr::Lit(FormulaVal::Bool(false)))
                } else {
                    // 裸标识符按列名处理
                    Ok(Expr::Call {
                        name: "prop".to_string(),
                        args: vec![Expr::Lit(FormulaVal::Str(name))],
                    })
                }
            }
            Token::LParen => {
                let expr = self.parse_or()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(CoreError::InvalidInput("expected ')'".into()));
                }
                Ok(expr)
            }
            _ => Err(CoreError::InvalidInput("unexpected token in formula".into())),
        }
    }
}

fn eval_expr(
    expr: &Expr,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<FormulaVal> {
    match expr {
        Expr::Lit(v) => Ok(v.clone()),
        Expr::Unary { op, expr } => {
            let v = eval_expr(expr, props, values)?;
            match op {
                Token::Minus => Ok(FormulaVal::Num(-v.as_num())),
                Token::Bang => Ok(FormulaVal::Bool(!v.as_bool())),
                _ => Ok(v),
            }
        }
        Expr::Binary { op, left, right } => {
            let l = eval_expr(left, props, values)?;
            match op {
                Token::AndAnd => {
                    if !l.as_bool() {
                        return Ok(FormulaVal::Bool(false));
                    }
                    return Ok(FormulaVal::Bool(
                        eval_expr(right, props, values)?.as_bool(),
                    ));
                }
                Token::OrOr => {
                    if l.as_bool() {
                        return Ok(FormulaVal::Bool(true));
                    }
                    return Ok(FormulaVal::Bool(
                        eval_expr(right, props, values)?.as_bool(),
                    ));
                }
                _ => {}
            }
            let r = eval_expr(right, props, values)?;
            match op {
                Token::Plus => match (&l, &r) {
                    (FormulaVal::Str(_), _) | (_, FormulaVal::Str(_)) => {
                        Ok(FormulaVal::Str(format!("{}{}", l.as_str(), r.as_str())))
                    }
                    _ => Ok(FormulaVal::Num(l.as_num() + r.as_num())),
                },
                Token::Minus => Ok(FormulaVal::Num(l.as_num() - r.as_num())),
                Token::Star => Ok(FormulaVal::Num(l.as_num() * r.as_num())),
                Token::Slash => {
                    let denom = r.as_num();
                    if denom.abs() < 1e-12 {
                        Ok(FormulaVal::Num(0.0))
                    } else {
                        Ok(FormulaVal::Num(l.as_num() / denom))
                    }
                }
                Token::Percent => {
                    let denom = r.as_num();
                    if denom.abs() < 1e-12 {
                        Ok(FormulaVal::Num(0.0))
                    } else {
                        Ok(FormulaVal::Num(l.as_num() % denom))
                    }
                }
                Token::EqEq => Ok(FormulaVal::Bool(l.as_str() == r.as_str())),
                Token::NotEq => Ok(FormulaVal::Bool(l.as_str() != r.as_str())),
                Token::Lt => Ok(FormulaVal::Bool(l.as_num() < r.as_num())),
                Token::Le => Ok(FormulaVal::Bool(l.as_num() <= r.as_num())),
                Token::Gt => Ok(FormulaVal::Bool(l.as_num() > r.as_num())),
                Token::Ge => Ok(FormulaVal::Bool(l.as_num() >= r.as_num())),
                _ => Ok(FormulaVal::Null),
            }
        }
        Expr::Call { name, args } => eval_call(name, args, props, values),
    }
}

fn eval_call(
    name: &str,
    args: &[Expr],
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<FormulaVal> {
    let fname = name.to_ascii_lowercase();
    if fname == "if" {
        if args.len() != 3 {
            return Err(CoreError::InvalidInput("if() requires 3 args".into()));
        }
        let cond = eval_expr(&args[0], props, values)?.as_bool();
        return eval_expr(if cond { &args[1] } else { &args[2] }, props, values);
    }

    let mut evaled = Vec::with_capacity(args.len());
    for a in args {
        evaled.push(eval_expr(a, props, values)?);
    }

    match fname.as_str() {
        "prop" => {
            let col = evaled.first().map(FormulaVal::as_str).unwrap_or_default();
            let Some(p) = props.get(col.as_str()) else {
                return Ok(FormulaVal::Null);
            };
            let v = values.get(&p.id).unwrap_or(&PropertyValue::Empty);
            Ok(match v {
                PropertyValue::Empty => FormulaVal::Null,
                PropertyValue::Number { value } => FormulaVal::Num(*value),
                PropertyValue::Checkbox { value } => FormulaVal::Bool(*value),
                other => FormulaVal::Str(other.display_text()),
            })
        }
        "concat" => Ok(FormulaVal::Str(
            evaled.iter().map(FormulaVal::as_str).collect::<String>(),
        )),
        "length" => Ok(FormulaVal::Num(
            evaled
                .first()
                .map(|v| v.as_str().chars().count() as f64)
                .unwrap_or(0.0),
        )),
        "upper" => Ok(FormulaVal::Str(
            evaled
                .first()
                .map(|v| v.as_str().to_uppercase())
                .unwrap_or_default(),
        )),
        "lower" => Ok(FormulaVal::Str(
            evaled
                .first()
                .map(|v| v.as_str().to_lowercase())
                .unwrap_or_default(),
        )),
        "format" => Ok(FormulaVal::Str(
            evaled.first().map(FormulaVal::as_str).unwrap_or_default(),
        )),
        "empty" => Ok(FormulaVal::Bool(
            evaled.first().is_none_or(|v| v.as_str().trim().is_empty()),
        )),
        "contains" => {
            let hay = evaled.first().map(FormulaVal::as_str).unwrap_or_default();
            let sub = evaled.get(1).map(FormulaVal::as_str).unwrap_or_default();
            Ok(FormulaVal::Bool(hay.contains(&sub)))
        }
        "round" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).round(),
        )),
        "floor" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).floor(),
        )),
        "ceil" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).ceil(),
        )),
        "abs" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).abs(),
        )),
        "min" => Ok(FormulaVal::Num(
            evaled
                .iter()
                .map(FormulaVal::as_num)
                .reduce(f64::min)
                .unwrap_or(0.0),
        )),
        "max" => Ok(FormulaVal::Num(
            evaled
                .iter()
                .map(FormulaVal::as_num)
                .reduce(f64::max)
                .unwrap_or(0.0),
        )),
        "now" => Ok(FormulaVal::Str(format_timestamp_date(crate::id::now_ms()))),
        "datebetween" => {
            let a = evaled.first().map(FormulaVal::as_str).unwrap_or_default();
            let b = evaled.get(1).map(FormulaVal::as_str).unwrap_or_default();
            match (parse_iso_date_days(&a), parse_iso_date_days(&b)) {
                (Some(da), Some(db)) => Ok(FormulaVal::Num((da - db) as f64)),
                _ => Ok(FormulaVal::Num(0.0)),
            }
        }
        _ => Err(CoreError::InvalidInput(format!("unknown formula fn: {name}"))),
    }
}

/// 解析并求值 Notion 风格公式
pub fn eval_formula(
    expr_src: &str,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<PropertyValue> {
    let tokens = tokenize(expr_src)?;
    if tokens.is_empty() {
        return Ok(PropertyValue::Empty);
    }
    let mut parser = Parser { tokens, pos: 0 };
    let ast = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err(CoreError::InvalidInput("trailing tokens in formula".into()));
    }
    Ok(eval_expr(&ast, props, values)?.into_property_value())
}

