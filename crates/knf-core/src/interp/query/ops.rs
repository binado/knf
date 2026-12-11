//! Scalar operations on native configuration values.

use super::{Budget, Invalid, Result, Value};
use jaq_core::ops::{Cmp, Math};

pub(super) fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

pub(super) fn number(s: &str) -> Result<Value> {
    if let Ok(i) = s.parse::<i64>() {
        return Ok(Value::Integer(i));
    }
    if let Ok(u) = s.parse::<u64>() {
        return Ok(Value::unsigned(u));
    }
    s.parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
        .map(Value::Float)
        .ok_or(Invalid("invalid number"))
}

pub(super) fn length(v: &Value) -> Result<Value> {
    let n = match v {
        Value::Null => 0,
        Value::String(s) => s.chars().count(),
        Value::Object(o) => o.len(),
        Value::Array(a) => a.len(),
        Value::Integer(i) => return Ok(Value::unsigned(i.unsigned_abs())),
        Value::Unsigned(_) => return Ok(v.clone()),
        Value::Float(f) => return Ok(Value::Float(f.abs())),
        _ => {
            return Err(Invalid(
                "length expects an array, object, string, number or null",
            ));
        }
    };
    Ok(Value::unsigned(n as u64))
}

fn integer(v: &Value) -> Option<i128> {
    match v {
        Value::Integer(i) => Some(i128::from(*i)),
        Value::Unsigned(u) => Some(i128::from(u.get())),
        _ => None,
    }
}

#[allow(clippy::cast_precision_loss)]
fn float(v: &Value) -> Result<f64> {
    match v {
        Value::Float(f) => Ok(*f),
        _ => integer(v)
            .map(|i| i as f64)
            .ok_or(Invalid("expected numeric operands")),
    }
}

fn arithmetic(op: Math, a: &Value, b: &Value) -> Result<Value> {
    if let (Some(x), Some(y)) = (integer(a), integer(b)) {
        let result = match op {
            Math::Add => x.checked_add(y),
            Math::Sub => x.checked_sub(y),
            Math::Mul => x.checked_mul(y),
            Math::Div | Math::Rem if y == 0 => return Err(Invalid("division by zero")),
            Math::Rem => Some(x % y),
            Math::Div if x % y == 0 => Some(x / y),
            Math::Div => return Ok(Value::Float(float(a)? / float(b)?)),
        }
        .ok_or(Invalid("integer overflow"))?;
        return i64::try_from(result)
            .map(Value::Integer)
            .or_else(|_| u64::try_from(result).map(Value::unsigned))
            .map_err(|_| Invalid("integer overflow"));
    }
    let (x, y) = (float(a)?, float(b)?);
    if y == 0.0 && matches!(op, Math::Div | Math::Rem) {
        return Err(Invalid("division by zero"));
    }
    let result = op.run(x, y);
    if result.is_finite() {
        Ok(Value::Float(result))
    } else {
        Err(Invalid("non-finite result"))
    }
}

/// Structural equality in which numbers compare by value, not representation.
#[allow(clippy::float_cmp)]
fn equal(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (integer(a), integer(b)) {
        return x == y;
    }
    if let (Ok(x), Ok(y)) = (float(a), float(b)) {
        return x == y;
    }
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| equal(v, w))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| equal(v, w)))
        }
        _ => a == b,
    }
}

pub(super) fn compare(op: Cmp, a: &Value, b: &Value) -> Result<bool> {
    match op {
        Cmp::Eq => return Ok(equal(a, b)),
        Cmp::Ne => return Ok(!equal(a, b)),
        Cmp::Lt | Cmp::Gt | Cmp::Le | Cmp::Ge => {}
    }
    if let (Some(x), Some(y)) = (integer(a), integer(b)) {
        return Ok(op.run(&x, &y));
    }
    if let (Ok(x), Ok(y)) = (float(a), float(b)) {
        return Ok(op.run(&x, &y));
    }
    match (a, b) {
        (Value::String(x), Value::String(y)) => Ok(op.run(x, y)),
        (Value::Bool(x), Value::Bool(y)) => Ok(op.run(x, y)),
        _ => Err(Invalid("expected comparable scalars")),
    }
}

/// `left op right`; `+` also concatenates strings.
pub(super) fn math(budget: &mut Budget, op: Math, left: Value, right: Value) -> Result<Value> {
    match (op, left, right) {
        (Math::Add, Value::String(mut a), Value::String(b)) => {
            budget.charge(1, a.len() + b.len())?;
            a.push_str(&b);
            Ok(Value::String(a))
        }
        (op, a, b) => arithmetic(op, &a, &b),
    }
}
