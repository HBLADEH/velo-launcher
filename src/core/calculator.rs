//! Bounded arithmetic used by the launcher. It never evaluates names, calls,
//! or implicit multiplication, and it has no access to the file system.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    Invalid,
    Limit,
    DivideByZero,
    RemainderByZero,
    ZeroPower,
    NonIntegerExponent,
    ExponentTooLarge,
    NonFinite,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "请在等号后输入算式",
            Self::Invalid => "请检查数字、运算符和括号",
            Self::Limit => "算式过长或嵌套过深",
            Self::DivideByZero => "除数不能为零",
            Self::RemainderByZero => "取余时除数不能为零",
            Self::ZeroPower => "零的指数必须大于零",
            Self::NonIntegerExponent => "指数必须是整数",
            Self::ExponentTooLarge => "指数的绝对值不能超过 100",
            Self::NonFinite => "数值超出可表示范围",
        }
    }
}

pub fn evaluate(input: &str) -> Result<String, Error> {
    if !input.starts_with('=') {
        return Err(Error::Invalid);
    }
    let body = &input[1..];
    if body.chars().nth(256).is_some() {
        return Err(Error::Limit);
    }
    let mut parser = Parser::new(body);
    parser.skip_space();
    if parser.pos == parser.text.len() {
        return Err(Error::Empty);
    }
    let value = parser.add_sub()?;
    parser.skip_space();
    if parser.pos != parser.text.len() {
        return Err(Error::Invalid);
    }
    format_value(value)
}

fn format_value(value: f64) -> Result<String, Error> {
    if !value.is_finite() {
        return Err(Error::NonFinite);
    }
    let value = if value == 0.0 { 0.0 } else { value };
    let scientific = format!("{value:.14e}");
    let (mantissa, exponent) = scientific.split_once('e').ok_or(Error::NonFinite)?;
    let exponent: i32 = exponent.parse().map_err(|_| Error::NonFinite)?;
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let point = 1 + exponent;
    if !(-6..=20).contains(&exponent) {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        return Ok(format!("{mantissa}e{exponent}"));
    }
    let mut text = if point <= 0 {
        format!(
            "{}0.{}{}",
            if negative { "-" } else { "" },
            "0".repeat((-point) as usize),
            digits
        )
    } else if point as usize >= digits.len() {
        format!(
            "{}{}{}",
            if negative { "-" } else { "" },
            digits,
            "0".repeat(point as usize - digits.len())
        )
    } else {
        format!(
            "{}{}.{}",
            if negative { "-" } else { "" },
            &digits[..point as usize],
            &digits[point as usize..]
        )
    };
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" {
        text = "0".into();
    }
    Ok(text)
}

struct Parser<'a> {
    text: &'a [u8],
    pos: usize,
    tokens: usize,
    depth: u8,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text: text.as_bytes(),
            pos: 0,
            tokens: 0,
            depth: 0,
        }
    }

    fn token(&mut self) -> Result<(), Error> {
        self.tokens += 1;
        if self.tokens > 128 {
            Err(Error::Limit)
        } else {
            Ok(())
        }
    }

    fn skip_space(&mut self) {
        while self.text.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos += 1;
        }
    }

    fn take(&mut self, byte: u8) -> Result<bool, Error> {
        self.skip_space();
        if self.text.get(self.pos) == Some(&byte) {
            self.token()?;
            self.pos += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn nested(&mut self, parse: fn(&mut Self) -> Result<f64, Error>) -> Result<f64, Error> {
        if self.depth >= 16 {
            return Err(Error::Limit);
        }
        self.depth += 1;
        let value = parse(self);
        self.depth -= 1;
        value
    }

    fn add_sub(&mut self) -> Result<f64, Error> {
        let mut value = self.mul_div()?;
        loop {
            let op = if self.take(b'+')? {
                Some(b'+')
            } else if self.take(b'-')? {
                Some(b'-')
            } else {
                None
            };
            let Some(op) = op else { break };
            let rhs = self.mul_div()?;
            value = if op == b'+' { value + rhs } else { value - rhs };
            if !value.is_finite() {
                return Err(Error::NonFinite);
            }
        }
        Ok(value)
    }

    fn mul_div(&mut self) -> Result<f64, Error> {
        let mut value = self.unary()?;
        loop {
            let op = if self.take(b'*')? {
                Some(b'*')
            } else if self.take(b'/')? {
                Some(b'/')
            } else if self.take(b'%')? {
                Some(b'%')
            } else {
                None
            };
            let Some(op) = op else { break };
            let rhs = self.unary()?;
            let nonzero = op != b'%' && value != 0.0 && rhs != 0.0;
            value = match op {
                b'*' => value * rhs,
                b'/' if rhs == 0.0 => return Err(Error::DivideByZero),
                b'/' => value / rhs,
                b'%' if rhs == 0.0 => return Err(Error::RemainderByZero),
                b'%' => value % rhs,
                _ => unreachable!(),
            };
            if !value.is_finite() || (nonzero && value == 0.0) {
                return Err(Error::NonFinite);
            }
        }
        Ok(value)
    }

    // Unary signs bind below exponentiation, so -2^2 is -(2^2), while 2^-3
    // remains valid as an exponent.
    fn unary(&mut self) -> Result<f64, Error> {
        if self.take(b'+')? {
            return self.nested(Self::unary);
        }
        if self.take(b'-')? {
            return Ok(-self.nested(Self::unary)?);
        }
        self.pow()
    }

    fn pow(&mut self) -> Result<f64, Error> {
        let base = self.primary()?;
        if !self.take(b'^')? {
            return Ok(base);
        }
        let exponent = self.nested(Self::unary)?;
        if exponent.fract() != 0.0 {
            return Err(Error::NonIntegerExponent);
        }
        if exponent.abs() > 100.0 {
            return Err(Error::ExponentTooLarge);
        }
        if base == 0.0 && exponent <= 0.0 {
            return Err(Error::ZeroPower);
        }
        let value = base.powf(exponent);
        if !value.is_finite() || (base != 0.0 && value == 0.0) {
            return Err(Error::NonFinite);
        }
        Ok(value)
    }

    fn primary(&mut self) -> Result<f64, Error> {
        if self.take(b'(')? {
            let value = self.nested(Self::add_sub)?;
            if !self.take(b')')? {
                return Err(Error::Invalid);
            }
            return Ok(value);
        }
        self.token()?;
        let start = self.pos;
        let mut dots = 0;
        while let Some(&current) = self.text.get(self.pos) {
            if current == b'.' {
                dots += 1;
                if dots > 1 {
                    return Err(Error::Invalid);
                }
                self.pos += 1;
            } else if current.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if start == self.pos || self.text[start..self.pos].iter().all(|b| *b == b'.') {
            return Err(Error::Invalid);
        }
        let value = std::str::from_utf8(&self.text[start..self.pos])
            .map_err(|_| Error::Invalid)?
            .parse::<f64>()
            .map_err(|_| Error::Invalid)?;
        if !value.is_finite() {
            return Err(Error::NonFinite);
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_and_precedence() {
        for (input, expected) in [
            ("=2^3^2", "512"),
            ("=-2^2", "-4"),
            ("=(-2)^2", "4"),
            ("=7%4", "3"),
            ("=2^-3", "0.125"),
            ("=0.1+0.2", "0.3"),
            ("=(100-15)/5", "17"),
            ("=(1280+320)*0.8", "1280"),
            ("=10^-10", "1e-10"),
            ("=10^100", "1e100"),
            ("=-0", "0"),
            ("=--2", "2"),
            ("=0*5", "0"),
            ("=6%3", "0"),
        ] {
            assert_eq!(evaluate(input).unwrap(), expected, "{input}");
        }
    }

    #[test]
    fn nonzero_results_must_not_underflow_to_zero() {
        for input in ["=0.0001^100", "=0.001^100*0.001^100", "=0.001^100/10^100"] {
            assert_eq!(evaluate(input), Err(Error::NonFinite), "{input}");
        }
        assert_eq!(evaluate("=0^0"), Err(Error::ZeroPower));
        assert_eq!(evaluate("=0^-2"), Err(Error::ZeroPower));
    }

    #[test]
    fn operators_and_parentheses_count_toward_shared_limits() {
        assert_eq!(evaluate(&format!("=+{}1", "1+".repeat(63))).unwrap(), "64");
        assert_eq!(
            evaluate(&format!("={}1", "1+".repeat(64))),
            Err(Error::Limit)
        );
        assert_eq!(evaluate(&format!("={}1", "1^".repeat(16))).unwrap(), "1");
        for prefix in ["1^", "+", "-"] {
            assert_eq!(
                evaluate(&format!("={}1", prefix.repeat(17))),
                Err(Error::Limit)
            );
        }
        assert_eq!(
            evaluate(&format!("=({}1)", "1^".repeat(16))),
            Err(Error::Limit)
        );
        assert_eq!(
            evaluate(&format!("={}1", "(1)+".repeat(32))),
            Err(Error::Limit)
        );
    }

    #[test]
    fn invalid_inputs_are_bounded() {
        for input in [
            "=", "=1/0", "=7%0", "=(2+", "=2^1.5", "=2^101", "=2*", "=2 3", "=sqrt(2)",
        ] {
            assert!(evaluate(input).is_err(), "{input}");
        }
        assert!(matches!(
            evaluate(&format!("={}", "1".repeat(257))),
            Err(Error::Limit)
        ));
    }
}
