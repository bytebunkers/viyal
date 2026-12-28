use interpreter::value::Value;
use vm::vm::VM;

fn emit_log(level: &str, args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err(format!("log.{} expects at least 1 argument", level.to_lowercase()));
    }
    let msg: Vec<String> = args.iter().map(|v| format!("{}", v)).collect();
    println!("[{}] {}", level, msg.join(" "));
    Ok(Value::Null)
}

pub fn info(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    emit_log("INFO", args)
}

pub fn warn(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    emit_log("WARN", args)
}

pub fn error(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    emit_log("ERROR", args)
}

pub fn debug(_vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    emit_log("DEBUG", args)
}
