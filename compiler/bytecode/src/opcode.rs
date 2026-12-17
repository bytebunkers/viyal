#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
    OpConstant(usize),
    OpAdd,
    OpSubtract,
    OpMultiply,
    OpDivide,
    OpEqual,
    OpNotEqual,
    OpLess,
    OpGreater,
    OpLessEqual,
    OpGreaterEqual,
    OpJump(usize),
    OpJumpIfFalse(usize),
    OpCall(usize, u8),       // function name index, arg count
    OpCallValue(u8),         // call closure/callable on stack with arg count
    OpCallNative(usize, u8), // index into constants (string name), arg count
    OpPrint,
    OpClass(usize),
    OpInherit(usize),                  // superclass name index
    OpMethod(usize, usize, u8),        // method name index, chunk index, arity
    OpMethodAsync(usize, usize, u8),   // async method name index, chunk index, arity
    OpFunction(usize, usize, u8),      // function name index, chunk index, arity
    OpFunctionAsync(usize, usize, u8), // async function name index, chunk index, arity
    OpClosure(usize, u8, u8),          // chunk index, arity, capture count
    OpConstruct(usize, u8),
    OpInvoke(usize, u8),
    OpGetProperty(usize),
    OpSetProperty(usize),
    OpGetLocal(usize),
    OpSetLocal(usize),
    OpGetCapture(usize),
    OpGetGlobal(usize),
    OpSetGlobal(usize),
    OpArray(usize),
    OpMap(usize),
    OpIndex,
    OpIndexSet,
    OpLength,
    OpTry,
    OpJumpIfOk(usize),
    OpError,
    OpAwait,
    OpDuplicate,
    OpPop,
    OpReturn,
}
