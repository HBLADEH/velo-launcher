//! Bounded arithmetic used by the launcher. It never evaluates names, calls,
//! or implicit multiplication, and it has no access to the file system.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    Invalid,
    Limit,
    DivideByZero,
    RemainderByZero,
    NonIntegerExponent,
    ExponentTooLarge,
    NonFinite,
}

pub fn evaluate(input: &str) -> Result<String, Error> {
    if !input.starts_with('=') {
        return Err(Error::Invalid);
    }
    let body = &input[1..];
    if body.chars().count() > 256 {
        return Err(Error::Limit);
    }
    let mut parser = Parser::new(body);
    let value = parser.add_sub()?.ok_or(Error::Empty)?;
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
    let mut text = if (-6..=20).contains(&exponent) {
        if point <= 0 {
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
        }
    } else {
        scientific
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

    fn take(&mut self, byte: u8) -> bool {
        self.skip_space();
        if self.text.get(self.pos) == Some(&byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn add_sub(&mut self) -> Result<Option<f64>, Error> {
        let mut value = self.mul_div()?.ok_or(Error::Empty)?;
        loop {
            let op = if self.take(b'+') {
                Some(b'+')
            } else if self.take(b'-') {
                Some(b'-')
            } else {
                None
            };
            let Some(op) = op else { break };
            let rhs = self.mul_div()?.ok_or(Error::Invalid)?;
            value = if op == b'+' { value + rhs } else { value - rhs };
        }
        Ok(Some(value))
    }

    fn mul_div(&mut self) -> Result<Option<f64>, Error> {
        let mut value = self.unary()?.ok_or(Error::Empty)?;
        loop {
            let op = if self.take(b'*') {
                Some(b'*')
            } else if self.take(b'/') {
                Some(b'/')
            } else if self.take(b'%') {
                Some(b'%')
            } else {
                None
            };
            let Some(op) = op else { break };
            let rhs = self.unary()?.ok_or(Error::Invalid)?;
            value = match op {
                b'*' => value * rhs,
                b'/' if rhs == 0.0 => return Err(Error::DivideByZero),
                b'/' => value / rhs,
                b'%' if rhs == 0.0 => return Err(Error::RemainderByZero),
                b'%' => value % rhs,
                _ => unreachable!(),
            };
            if !value.is_finite() {
                return Err(Error::NonFinite);
            }
        }
        Ok(Some(value))
    }

    // Unary signs bind below exponentiation, so -2^2 is -(2^2), while 2^-3
    // remains valid as an exponent.
    fn unary(&mut self) -> Result<Option<f64>, Error> {
        self.skip_space();
        if self.take(b'+') {
            return self.unary();
        }
        if self.take(b'-') {
            return Ok(Some(-self.pow()?.ok_or(Error::Invalid)?));
        }
        self.pow()
    }

    fn pow(&mut self) -> Result<Option<f64>, Error> {
        let Some(base) = self.primary()? else {
            return Ok(None);
        };
        if !self.take(b'^') {
            return Ok(Some(base));
        }
        let exponent = self.unary()?.ok_or(Error::Invalid)?;
        if exponent.fract() != 0.0 {
            return Err(Error::NonIntegerExponent);
        }
        if exponent.abs() > 100.0 {
            return Err(Error::ExponentTooLarge);
        }
        if base == 0.0 && exponent <= 0.0 {
            return Err(Error::DivideByZero);
        }
        let value = base.powf(exponent);
        if !value.is_finite() {
            return Err(Error::NonFinite);
        }
        Ok(Some(value))
    }

    fn primary(&mut self) -> Result<Option<f64>, Error> {
        self.skip_space();
        let Some(&byte) = self.text.get(self.pos) else {
            return Ok(None);
        };
        if byte == b'(' {
            self.token()?;
            self.pos += 1;
            self.depth += 1;
            if self.depth > 16 {
                return Err(Error::Limit);
            }
            let value = self.add_sub()?.ok_or(Error::Invalid)?;
            self.depth -= 1;
            if !self.take(b')') {
                return Err(Error::Invalid);
            }
            return Ok(Some(value));
        }
        if !byte.is_ascii_digit() && byte != b'.' {
            return Ok(None);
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
        Ok(Some(value))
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
        ] {
            assert_eq!(evaluate(input).unwrap(), expected, "{input}");
        }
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
