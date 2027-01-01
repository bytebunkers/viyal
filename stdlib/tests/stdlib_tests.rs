use bytecode::chunk::Chunk;
use bytecode::opcode::OpCode;
use interpreter::value::Value;
use stdlib::register_stdlib;
use vm::vm::{InterpretResult, VM};

#[test]
fn test_stdlib_math_abs() {
    let mut chunk = Chunk::new();

    // push arg: -100
    let arg_idx = chunk.add_constant(Value::Integer(-100));
    chunk.write(OpCode::OpConstant(arg_idx), 1);

    // push function name
    let name_idx = chunk.add_constant(Value::String("Math_abs".to_string()));

    // Call Native
    chunk.write(OpCode::OpCallNative(name_idx, 1), 1);
    chunk.write(OpCode::OpReturn, 1);

    let program = bytecode::compiler::CompiledProgram {
        main_chunk: chunk,
        method_chunks: vec![],
    };
    let mut vm = VM::new(program);
    register_stdlib(&mut vm);

    let mut output = String::new();
    let result = vm.run(&mut output);

    assert!(matches!(result, InterpretResult::Ok));
    // Verify result manually or let the VM push to stack and check stack.
    // In our VM architecture, the result is left on the stack.
}

#[test]
fn test_stdlib_channel_module() {
    let src = r#"
        class Main {
            void run() {
                var ch = channel.create();
                channel.send(ch, 123);
                var val = channel.recv(ch);
                print(val);
                channel.close(ch);
            }
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().unwrap();
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).unwrap();
    let compiled = bytecode::compiler::BytecodeCompiler::new()
        .compile(&program)
        .unwrap();
    let mut vm = VM::new(compiled);
    register_stdlib(&mut vm);
    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "VM error: {:?}", res);
    assert_eq!(output, "123\n");
}

#[test]
fn test_collections_encoding_and_log_modules() {
    let src = r#"
        class Main {
            void run() {
                var arr = collections.range(1, 4);
                var rev = collections.reverse(arr);
                print(rev[0]);
                print(collections.contains(arr, 2));

                var m = {"b": 2, "a": 1};
                var ks = collections.keys(m);
                print(ks[0]);
                print(collections.hasKey(m, "a"));

                var hex = encoding.hexEncode("hi");
                print(hex);
                print(encoding.hexDecode(hex));

                var b64 = encoding.base64Encode("viyal");
                print(encoding.base64Decode(b64));
                print(encoding.fnv1a("viyal") != 0);

                log.info("stdlib ok");
            }
        }
    "#;

    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = bytecode::compiler::BytecodeCompiler::new()
        .compile(&program)
        .unwrap();
    let mut vm = VM::new(compiled);
    register_stdlib(&mut vm);

    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "VM error: {:?}", res);
    assert_eq!(output, "3\ntrue\na\ntrue\n6869\nhi\nviyal\ntrue\n");
}

#[test]
fn test_csv_url_and_crypto_modules() {
    let src = r#"
        void main() {
            var csv_line = csv.stringifyRow(["ada", "42", "hello, world"]);
            print(csv_line);
            var row = csv.parseLine(csv_line);
            print(row[0]);
            print(row[2]);

            var enc = url.encode("hi viyal!");
            print(enc);
            print(url.decode(enc));

            print(crypto.sha256("abc"));
            var id = crypto.uuid();
            print(str.len(id));
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = bytecode::compiler::BytecodeCompiler::new()
        .compile(&program)
        .unwrap();
    let mut vm = VM::new(compiled);
    register_stdlib(&mut vm);

    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "VM error: {:?}", res);
    assert_eq!(
        output,
        "ada,42,\"hello, world\"\nada\nhello, world\nhi%20viyal%21\nhi viyal!\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n36\n"
    );
}

#[test]
fn test_broad_stdlib_modules() {
    let src = r#"
        void main() {
            print(bits.xor(10, 6));
            print(bits.shl(1, 5));
            print(bits.popcount(7));

            print(text.slugify("Hello Viyal World!"));
            print(text.capitalize("viyal"));
            print(text.padLeft("7", 3, "0"));

            var nums = [10, 20, 30, 40];
            print(stats.sum(nums));
            print(stats.mean(nums));
            print(stats.median(nums));

            print(validate.isEmail("dev@viyal.org"));
            print(validate.isUrl("https://viyal.org"));
            print(validate.isHex("deadbeef"));

            var cfg = ini.parseEnv("HOST=localhost\nPORT=8080\n");
            print(cfg["PORT"]);

            var raw = bytes.fromString("hi");
            var enc = bytes.xor(raw, 42);
            print(bytes.toString(bytes.xor(enc, 42)));
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = bytecode::compiler::BytecodeCompiler::new()
        .compile(&program)
        .unwrap();
    let mut vm = VM::new(compiled);
    register_stdlib(&mut vm);

    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "VM error: {:?}", res);
    assert_eq!(
        output,
        "12\n32\n3\nhello-viyal-world\nViyal\n007\n100\n25\n25\ntrue\ntrue\ntrue\n8080\nhi\n"
    );
}
