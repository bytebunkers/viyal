use crate::diagnostics::byte_offset_to_position;
use ast::{Decl, Stmt};
use lsp_types::{
    CompletionItem, CompletionItemKind, Hover, HoverContents, Location, MarkupContent,
    MarkupKind, Position, Range, Url,
};
use parser::Parser;
use typechecker::TypeChecker;

fn position_to_byte_offset(text: &str, pos: Position) -> usize {
    let mut cur_line = 0;
    let mut cur_col = 0;
    for (byte_idx, ch) in text.char_indices() {
        if cur_line == pos.line && cur_col == pos.character {
            return byte_idx;
        }
        if ch == '\n' {
            if cur_line == pos.line {
                return byte_idx;
            }
            cur_line += 1;
            cur_col = 0;
        } else {
            cur_col += 1;
        }
    }
    text.len()
}

pub fn word_at_position(text: &str, pos: Position) -> Option<String> {
    let offset = position_to_byte_offset(text, pos);
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    let mut start = offset.min(bytes.len());
    if start == bytes.len() && start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    } else if start < bytes.len() && !is_ident(bytes[start]) && start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    if start >= bytes.len() || !is_ident(bytes[start]) {
        return None;
    }
    while start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = start;
    while end < bytes.len() && is_ident(bytes[end]) {
        end += 1;
    }
    Some(text[start..end].to_string())
}

pub fn provide_hover(text: &str, pos: Position) -> Option<Hover> {
    let word = word_at_position(text, pos)?;
    let mut parser = Parser::new(text);
    let program = parser.parse_program().ok()?;
    let mut tc = TypeChecker::new();
    let _ = tc.check_program(&program);

    let mut info: Option<String> = None;

    if let Some(cls) = tc.env.classes.get(&word) {
        let methods: Vec<&String> = cls.methods.keys().collect();
        info = Some(format!(
            "```viyal\nclass {} // {} methods\n```",
            word,
            methods.len()
        ));
    } else if let Some(func) = tc.env.functions.get(&word) {
        let params: Vec<String> = func.params.iter().map(|t| t.to_string()).collect();
        let ret = func
            .return_type
            .as_ref()
            .map(|t| t.to_string())
            .unwrap_or_else(|| "void".to_string());
        info = Some(format!(
            "```viyal\n{} {}({})\n```",
            ret,
            word,
            params.join(", ")
        ));
    } else if let Some(ty) = tc.env.type_aliases.get(&word) {
        info = Some(format!("```viyal\ntype {} = {};\n```", word, ty));
    } else if [
        "math", "fs", "os", "time", "http", "json", "path", "process", "str", "channel",
    ]
    .contains(&word.as_str())
    {
        info = Some(format!("Standard library module `{}`", word));
    }

    info.map(|value| Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: None,
    })
}

pub fn provide_completion(text: &str, _pos: Position) -> Vec<CompletionItem> {
    let mut items = Vec::new();
    for kw in [
        "class", "extends", "implements", "var", "mut", "if", "else", "for", "while", "return",
        "match", "async", "await", "fn", "new", "this", "true", "false", "null", "type", "import",
        "export",
    ] {
        items.push(CompletionItem {
            label: kw.to_string(),
            kind: Some(CompletionItemKind::KEYWORD),
            ..Default::default()
        });
    }

    for module in [
        "math", "fs", "os", "time", "http", "json", "path", "process", "str", "channel", "print",
        "assert", "assertEq", "error",
    ] {
        items.push(CompletionItem {
            label: module.to_string(),
            kind: Some(CompletionItemKind::MODULE),
            ..Default::default()
        });
    }

    let mut parser = Parser::new(text);
    if let Ok(program) = parser.parse_program() {
        for decl in &program.declarations {
            match &decl.node {
                Decl::Class { name, methods, .. } => {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::CLASS),
                        ..Default::default()
                    });
                    for m in methods {
                        items.push(CompletionItem {
                            label: m.name.clone(),
                            kind: Some(CompletionItemKind::METHOD),
                            ..Default::default()
                        });
                    }
                }
                Decl::Function(m, _) => {
                    items.push(CompletionItem {
                        label: m.name.clone(),
                        kind: Some(CompletionItemKind::FUNCTION),
                        ..Default::default()
                    });
                }
                Decl::VarDecl { name, .. } => {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::VARIABLE),
                        ..Default::default()
                    });
                }
                Decl::TypeAlias { name, .. } => {
                    items.push(CompletionItem {
                        label: name.clone(),
                        kind: Some(CompletionItemKind::TYPE_PARAMETER),
                        ..Default::default()
                    });
                }
                Decl::Import { .. } => {}
            }
        }
    }

    items
}

fn find_var_in_stmt(stmt: &ast::Spanned<Stmt>, target: &str) -> Option<ast::Span> {
    match &stmt.node {
        Stmt::VarDecl { name, .. } if name == target => Some(stmt.span.clone()),
        Stmt::Block(stmts) => {
            for s in stmts {
                if let Some(sp) = find_var_in_stmt(s, target) {
                    return Some(sp);
                }
            }
            None
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => find_var_in_stmt(then_branch, target)
            .or_else(|| else_branch.as_ref().and_then(|b| find_var_in_stmt(b, target))),
        Stmt::While { body, .. }
        | Stmt::ForIn { body, .. }
        | Stmt::ForRange { body, .. } => find_var_in_stmt(body, target),
        _ => None,
    }
}

pub fn provide_definition(text: &str, uri: Url, pos: Position) -> Option<Location> {
    let word = word_at_position(text, pos)?;
    let mut parser = Parser::new(text);
    let program = parser.parse_program().ok()?;

    let mut found_span: Option<ast::Span> = None;
    for decl in &program.declarations {
        match &decl.node {
            Decl::Class { name, methods, .. } => {
                if name == &word {
                    found_span = Some(decl.span.clone());
                    break;
                }
                for m in methods {
                    if m.name == word {
                        found_span = Some(m.body.span.clone());
                        break;
                    }
                    if let Some(sp) = find_var_in_stmt(&m.body, &word) {
                        found_span = Some(sp);
                    }
                }
            }
            Decl::Function(m, _) => {
                if m.name == word {
                    found_span = Some(decl.span.clone());
                    break;
                }
                if let Some(sp) = find_var_in_stmt(&m.body, &word) {
                    found_span = Some(sp);
                }
            }
            Decl::TypeAlias { name, .. } | Decl::VarDecl { name, .. } if name == &word => {
                found_span = Some(decl.span.clone());
                break;
            }
            _ => {}
        }
        if found_span.is_some() {
            break;
        }
    }

    found_span.map(|span| Location {
        uri,
        range: Range {
            start: byte_offset_to_position(text, span.start),
            end: byte_offset_to_position(text, span.end),
        },
    })
}
