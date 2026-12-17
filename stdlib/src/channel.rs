use interpreter::value::Value;
use vm::object::{ChannelObj, GcObj};
use vm::vm::VM;

pub fn channel_new(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    let (sender, receiver) = if let Some(Value::Integer(cap)) = args.first() {
        concurrency::bounded::<Value>((*cap).max(1) as usize)
    } else {
        concurrency::channel::<Value>()
    };
    let handle = vm.allocate(GcObj::Channel(ChannelObj { sender, receiver }));
    Ok(Value::Object(handle))
}

pub fn channel_send(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 2 {
        return Err("channel.send expects 2 arguments (ch, val)".to_string());
    }
    let sender = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Channel(ch)) => ch.sender.clone(),
            _ => return Err("Expected channel object".to_string()),
        },
        _ => return Err("Expected channel object".to_string()),
    };
    sender.send(args[1].clone())?;
    Ok(Value::Null)
}

pub fn channel_recv(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("channel.recv expects 1 argument (ch)".to_string());
    }
    let receiver = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Channel(ch)) => ch.receiver.clone(),
            _ => return Err("Expected channel object".to_string()),
        },
        _ => return Err("Expected channel object".to_string()),
    };
    Ok(receiver.recv().unwrap_or(Value::Null))
}

pub fn channel_try_recv(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("channel.tryRecv expects 1 argument (ch)".to_string());
    }
    let receiver = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Channel(ch)) => ch.receiver.clone(),
            _ => return Err("Expected channel object".to_string()),
        },
        _ => return Err("Expected channel object".to_string()),
    };
    Ok(receiver.try_recv().unwrap_or(Value::Null))
}

pub fn channel_close(vm: &mut VM, args: &[Value]) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("channel.close expects 1 argument (ch)".to_string());
    }
    let sender = match &args[0] {
        Value::Object(h) => match vm.get_obj(*h) {
            Some(GcObj::Channel(ch)) => ch.sender.clone(),
            _ => return Err("Expected channel object".to_string()),
        },
        _ => return Err("Expected channel object".to_string()),
    };
    sender.close();
    Ok(Value::Null)
}
