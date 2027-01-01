use interpreter::value::Value;
use vm::vm::VM;

fn two_ints(name: &str, args: &[Value]) -> Result<(i64, i64), String> {
    if args.len() != 2 {
        return Err(format!("bits.{} expects 2 arguments", name));
    }
    match (&args[0], &args[1]) {
        (Value::Integer(a), Value::Integer(b)) => Ok((*a, *b)),
        _ => Err(format!("bits.{} expects integer arguments", name)),
    }
}

pub fn and(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let (a, b) = two_ints("and", args)?;
    Ok(Value::Integer(a & b))
}

pub fn or(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let (a, b) = two_ints("or", args)?;
    Ok(Value::Integer(a | b))
}

pub fn xor(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let (a, b) = two_ints("xor", args)?;
    Ok(Value::Integer(a ^ b))
}

pub fn not(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("bits.not expects 1 argument".to_string());
    }
    match &args[0] {
        Value::Integer(a) => Ok(Value::Integer(!*a)),
        _ => Err("bits.not expects an integer".to_string()),
    }
}

pub fn shl(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let (a, b) = two_ints("shl", args)?;
    Ok(Value::Integer(a.wrapping_shl((b & 63) as u32)))
}

pub fn shr(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let (a, b) = two_ints("shr", args)?;
    Ok(Value::Integer(a.wrapping_shr((b & 63) as u32)))
}

pub fn popcount(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("bits.popcount expects 1 argument".to_string());
    }
    match &args[0] {
        Value::Integer(a) => Ok(Value::Integer(a.count_ones() as i64)),
        _ => Err("bits.popcount expects an integer".to_string()),
    }
}
