//! 数据库公式（Formula）词法分析器、递归下降 AST 解析器与安全沙箱求值器

use super::{DbProperty, PropertyValue, format_timestamp_date, parse_iso_date_days};
use crate::id::Id;
use crate::error::{CoreError, CoreResult};
use std::cmp::Ordering;
use std::collections::HashMap;

/// 解析器/求值器递归深度上限，防止恶意公式导致栈溢出
const MAX_FORMULA_NESTING_DEPTH: usize = 128;
const MAX_FORMULA_EVAL_DEPTH: usize = 256;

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

fn vals_eq(l: &FormulaVal, r: &FormulaVal) -> bool {
    match (l, r) {
        (FormulaVal::Num(a), FormulaVal::Num(b)) => a == b || (a - b).abs() <= 1e-9,
        (FormulaVal::Bool(a), FormulaVal::Bool(b)) => a == b,
        (FormulaVal::Num(_), FormulaVal::Bool(_)) | (FormulaVal::Bool(_), FormulaVal::Num(_)) => {
            (l.as_num() - r.as_num()).abs() <= 1e-9
        }
        (FormulaVal::Str(a), FormulaVal::Str(b)) => a == b,
        (FormulaVal::Null, FormulaVal::Null) => true,
        (FormulaVal::Null, FormulaVal::Str(s)) | (FormulaVal::Str(s), FormulaVal::Null) => s.is_empty(),
        _ => l.as_str() == r.as_str(),
    }
}

fn vals_cmp(l: &FormulaVal, r: &FormulaVal) -> Ordering {
    match (l, r) {
        (FormulaVal::Str(a), FormulaVal::Str(b)) => a.cmp(b),
        _ => l
            .as_num()
            .partial_cmp(&r.as_num())
            .unwrap_or(Ordering::Equal),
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

/// 解析结果附带 AST 深度，使二元运算链在构建阶段就受深度上限约束
struct ParsedExpr {
    expr: Expr,
    depth: usize,
}

impl ParsedExpr {
    fn leaf(expr: Expr) -> Self {
        Self { expr, depth: 1 }
    }

    fn with_children(expr: Expr, max_child_depth: usize) -> CoreResult<Self> {
        let depth = max_child_depth.saturating_add(1);
        if depth > MAX_FORMULA_NESTING_DEPTH {
            return Err(CoreError::InvalidInput("formula nesting too deep".into()));
        }
        Ok(Self { expr, depth })
    }

    fn binary(op: Token, left: Self, right: Self) -> CoreResult<Self> {
        let child_depth = left.depth.max(right.depth);
        Self::with_children(
            Expr::Binary {
                op,
                left: Box::new(left.expr),
                right: Box::new(right.expr),
            },
            child_depth,
        )
    }

    fn unary(op: Token, inner: Self) -> CoreResult<Self> {
        let child_depth = inner.depth;
        Self::with_children(
            Expr::Unary {
                op,
                expr: Box::new(inner.expr),
            },
            child_depth,
        )
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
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

    fn parse_or(&mut self) -> CoreResult<ParsedExpr> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Token::OrOr)) {
            let op = self.next().unwrap_or(Token::OrOr);
            let right = self.parse_and()?;
            left = ParsedExpr::binary(op, left, right)?;
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> CoreResult<ParsedExpr> {
        let mut left = self.parse_cmp()?;
        while matches!(self.peek(), Some(Token::AndAnd)) {
            let op = self.next().unwrap_or(Token::AndAnd);
            let right = self.parse_cmp()?;
            left = ParsedExpr::binary(op, left, right)?;
        }
        Ok(left)
    }

    fn parse_cmp(&mut self) -> CoreResult<ParsedExpr> {
        let mut left = self.parse_add()?;
        while matches!(
            self.peek(),
            Some(Token::EqEq | Token::NotEq | Token::Lt | Token::Le | Token::Gt | Token::Ge)
        ) {
            let op = self.next().unwrap_or(Token::EqEq);
            let right = self.parse_add()?;
            left = ParsedExpr::binary(op, left, right)?;
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> CoreResult<ParsedExpr> {
        let mut left = self.parse_mul()?;
        while matches!(self.peek(), Some(Token::Plus | Token::Minus)) {
            let op = self.next().unwrap_or(Token::Plus);
            let right = self.parse_mul()?;
            left = ParsedExpr::binary(op, left, right)?;
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> CoreResult<ParsedExpr> {
        let mut left = self.parse_unary()?;
        while matches!(self.peek(), Some(Token::Star | Token::Slash | Token::Percent)) {
            let op = self.next().unwrap_or(Token::Star);
            let right = self.parse_unary()?;
            left = ParsedExpr::binary(op, left, right)?;
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> CoreResult<ParsedExpr> {
        self.depth += 1;
        if self.depth > MAX_FORMULA_NESTING_DEPTH {
            self.depth -= 1;
            return Err(CoreError::InvalidInput("formula nesting too deep".into()));
        }
        let result = self.parse_unary_inner();
        self.depth -= 1;
        result
    }

    fn parse_unary_inner(&mut self) -> CoreResult<ParsedExpr> {
        if matches!(self.peek(), Some(Token::Minus | Token::Bang)) {
            let op = self.next().unwrap_or(Token::Minus);
            let expr = self.parse_unary()?;
            return ParsedExpr::unary(op, expr);
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> CoreResult<ParsedExpr> {
        let Some(tok) = self.next() else {
            return Err(CoreError::InvalidInput("unexpected end of formula".into()));
        };
        match tok {
            Token::Num(n) => Ok(ParsedExpr::leaf(Expr::Lit(FormulaVal::Num(n)))),
            Token::Str(s) => Ok(ParsedExpr::leaf(Expr::Lit(FormulaVal::Str(s)))),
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
                    let max_arg_depth = args.iter().map(|a| a.depth).max().unwrap_or(0);
                    let expr_args = args.into_iter().map(|a| a.expr).collect();
                    ParsedExpr::with_children(Expr::Call { name, args: expr_args }, max_arg_depth)
                } else if name.eq_ignore_ascii_case("true") {
                    Ok(ParsedExpr::leaf(Expr::Lit(FormulaVal::Bool(true))))
                } else if name.eq_ignore_ascii_case("false") {
                    Ok(ParsedExpr::leaf(Expr::Lit(FormulaVal::Bool(false))))
                } else {
                    // 裸标识符按列名处理
                    ParsedExpr::with_children(
                        Expr::Call {
                            name: "prop".to_string(),
                            args: vec![Expr::Lit(FormulaVal::Str(name))],
                        },
                        1,
                    )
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
    eval_expr_depth(expr, props, values, 0)
}

fn eval_expr_depth(
    expr: &Expr,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
    depth: usize,
) -> CoreResult<FormulaVal> {
    if depth > MAX_FORMULA_EVAL_DEPTH {
        return Err(CoreError::InvalidInput(
            "formula expression too deep".into(),
        ));
    }
    match expr {
        Expr::Lit(v) => Ok(v.clone()),
        Expr::Unary { op, expr } => {
            let v = eval_expr_depth(expr, props, values, depth + 1)?;
            match op {
                Token::Minus => Ok(FormulaVal::Num(-v.as_num())),
                Token::Bang => Ok(FormulaVal::Bool(!v.as_bool())),
                _ => Ok(v),
            }
        }
        Expr::Binary { op, left, right } => {
            let l = eval_expr_depth(left, props, values, depth + 1)?;
            match op {
                Token::AndAnd => {
                    if !l.as_bool() {
                        return Ok(FormulaVal::Bool(false));
                    }
                    return Ok(FormulaVal::Bool(
                        eval_expr_depth(right, props, values, depth + 1)?.as_bool(),
                    ));
                }
                Token::OrOr => {
                    if l.as_bool() {
                        return Ok(FormulaVal::Bool(true));
                    }
                    return Ok(FormulaVal::Bool(
                        eval_expr_depth(right, props, values, depth + 1)?.as_bool(),
                    ));
                }
                _ => {}
            }
            let r = eval_expr_depth(right, props, values, depth + 1)?;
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
                Token::EqEq => Ok(FormulaVal::Bool(vals_eq(&l, &r))),
                Token::NotEq => Ok(FormulaVal::Bool(!vals_eq(&l, &r))),
                Token::Lt => Ok(FormulaVal::Bool(vals_cmp(&l, &r) == Ordering::Less)),
                Token::Le => Ok(FormulaVal::Bool(vals_cmp(&l, &r) != Ordering::Greater)),
                Token::Gt => Ok(FormulaVal::Bool(vals_cmp(&l, &r) == Ordering::Greater)),
                Token::Ge => Ok(FormulaVal::Bool(vals_cmp(&l, &r) != Ordering::Less)),
                _ => Ok(FormulaVal::Null),
            }
        }
        Expr::Call { name, args } => eval_call(name, args, props, values, depth + 1),
    }
}

fn eval_call(
    name: &str,
    args: &[Expr],
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
    depth: usize,
) -> CoreResult<FormulaVal> {
    if depth > MAX_FORMULA_EVAL_DEPTH {
        return Err(CoreError::InvalidInput(
            "formula expression too deep".into(),
        ));
    }
    let fname = name.to_ascii_lowercase();
    if fname == "if" {
        if args.len() != 3 {
            return Err(CoreError::InvalidInput("if() requires 3 args".into()));
        }
        let cond = eval_expr_depth(&args[0], props, values, depth + 1)?.as_bool();
        return eval_expr_depth(
            if cond { &args[1] } else { &args[2] },
            props,
            values,
            depth + 1,
        );
    }

    let mut evaled = Vec::with_capacity(args.len());
    for a in args {
        evaled.push(eval_expr_depth(a, props, values, depth + 1)?);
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

/// 预解析后的公式 AST（可按属性缓存后跨行复用，避免每行重复词法/语法分析）
#[derive(Clone, Debug)]
pub struct FormulaAst {
    expr: Option<Expr>,
}

impl FormulaAst {
    /// 提取公式中通过 `prop("名称")` 或裸标识符引用的属性名
    pub fn referenced_props(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(expr) = &self.expr {
            collect_prop_refs(expr, &mut out);
        }
        out
    }
}

fn collect_prop_refs(root: &Expr, out: &mut Vec<String>) {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            Expr::Lit(_) => {}
            Expr::Unary { expr, .. } => stack.push(expr),
            Expr::Binary { left, right, .. } => {
                stack.push(right);
                stack.push(left);
            }
            Expr::Call { name, args } => {
                if name.eq_ignore_ascii_case("prop")
                    && let Some(Expr::Lit(FormulaVal::Str(col))) = args.first()
                {
                    out.push(col.clone());
                }
                for arg in args.iter().rev() {
                    stack.push(arg);
                }
            }
        }
    }
}

/// 解析公式源码为可复用 AST（空表达式返回空 AST，求值结果为 Empty）
pub fn parse_formula(expr_src: &str) -> CoreResult<FormulaAst> {
    let tokens = tokenize(expr_src)?;
    if tokens.is_empty() {
        return Ok(FormulaAst { expr: None });
    }
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let expr = parser.parse_or()?.expr;
    if parser.pos < parser.tokens.len() {
        return Err(CoreError::InvalidInput("trailing tokens in formula".into()));
    }
    Ok(FormulaAst { expr: Some(expr) })
}

/// 对已解析 AST 求值
pub fn eval_formula_ast(
    ast: &FormulaAst,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<PropertyValue> {
    let Some(expr) = &ast.expr else {
        return Ok(PropertyValue::Empty);
    };
    Ok(eval_expr(expr, props, values)?.into_property_value())
}

/// 解析并求值 Notion 风格公式
pub fn eval_formula(
    expr_src: &str,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<PropertyValue> {
    let ast = parse_formula(expr_src)?;
    eval_formula_ast(&ast, props, values)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn eval(src: &str) -> CoreResult<PropertyValue> {
        let props: HashMap<&str, &DbProperty> = HashMap::new();
        let values: HashMap<Id, PropertyValue> = HashMap::new();
        eval_formula(src, &props, &values)
    }

    #[test]
    fn numeric_equality_and_string_ordering_are_exact() {
        assert_eq!(
            eval("1.001 == 1.004").unwrap(),
            PropertyValue::Checkbox { value: false }
        );
        assert_eq!(
            eval("0 == 0.001").unwrap(),
            PropertyValue::Checkbox { value: false }
        );
        assert_eq!(
            eval("0.1 + 0.2 == 0.3").unwrap(),
            PropertyValue::Checkbox { value: true }
        );
        assert_eq!(
            eval("1 == 1.0").unwrap(),
            PropertyValue::Checkbox { value: true }
        );
        assert_eq!(
            eval("1.005 != 1.004").unwrap(),
            PropertyValue::Checkbox { value: true }
        );
        assert_eq!(
            eval("\"abc\" == \"abd\"").unwrap(),
            PropertyValue::Checkbox { value: false }
        );
        assert_eq!(
            eval("\"abc\" < \"abd\"").unwrap(),
            PropertyValue::Checkbox { value: true }
        );
        assert_eq!(
            eval("\"abd\" <= \"abc\"").unwrap(),
            PropertyValue::Checkbox { value: false }
        );
    }

    #[test]
    fn large_number_equality_uses_absolute_epsilon() {
        assert_eq!(
            eval("1000000000 == 1000000001").unwrap(),
            PropertyValue::Checkbox { value: false }
        );
        assert_eq!(
            eval("1700000000000 == 1700000000001").unwrap(),
            PropertyValue::Checkbox { value: false }
        );
        assert_eq!(
            eval("1000000000 == 1000000000").unwrap(),
            PropertyValue::Checkbox { value: true }
        );
    }

    #[test]
    fn deep_nesting_returns_error_instead_of_overflowing_stack() {
        let nested = format!("{}1{}", "(".repeat(2000), ")".repeat(2000));
        assert!(matches!(eval(&nested), Err(CoreError::InvalidInput(_))));
        let unary = format!("{}1", "-".repeat(2000));
        assert!(matches!(eval(&unary), Err(CoreError::InvalidInput(_))));
        let chain = (0..2000).map(|i| format!("1+{}", i + 1)).collect::<String>();
        assert!(matches!(eval(&chain), Err(CoreError::InvalidInput(_))));
    }
}

