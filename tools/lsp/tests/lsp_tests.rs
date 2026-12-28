#[cfg(test)]
mod tests {
    use lsp::intelligence::{
        provide_completion, provide_definition, provide_formatting, provide_hover,
    };
    use lsp_types::{Position, Url};

    #[test]
    fn test_lsp_hover_completion_and_definition() {
        let src = "int add(int a, int b) {\n    return a + b;\n}\nvoid main() {\n    var x = add(1, 2);\n}\n";
        let uri = Url::parse("file:///test.vyl").unwrap();

        // Hover over `add` on line 4 (`    var x = add(1, 2);`)
        let hover = provide_hover(
            src,
            Position {
                line: 4,
                character: 13,
            },
        )
        .expect("Expected hover info for add");
        let lsp_types::HoverContents::Markup(m) = hover.contents else {
            panic!("Expected markup");
        };
        assert!(m.value.contains("int add(int, int)"));

        // Completion includes `add`, keywords, and stdlib modules
        let items = provide_completion(
            src,
            Position {
                line: 4,
                character: 4,
            },
        );
        assert!(items.iter().any(|i| i.label == "add"));
        assert!(items.iter().any(|i| i.label == "channel"));

        // Goto definition for `add` jumps to line 0
        let loc = provide_definition(
            src,
            uri,
            Position {
                line: 4,
                character: 13,
            },
        )
        .expect("Expected definition location");
        assert_eq!(loc.range.start.line, 0);
    }

    #[test]
    fn test_lsp_formatting_and_dot_completion() {
        let messy = "void main(){print(1);}";
        let edits = provide_formatting(messy).expect("Expected formatting edit");
        assert_eq!(edits.len(), 1);
        assert!(edits[0].new_text.contains("void main()"));
        assert!(edits[0].new_text.contains('\n'));

        let math_src = "void main() {\n    math.\n}\n";
        let math_items = provide_completion(
            math_src,
            Position {
                line: 1,
                character: 9,
            },
        );
        assert!(math_items.iter().any(|i| i.label == "abs"));
        assert!(math_items.iter().any(|i| i.label == "sqrt"));
        assert!(!math_items.iter().any(|i| i.label == "class"));

        let json_src = "void main() {\n    json.st\n}\n";
        let json_items = provide_completion(
            json_src,
            Position {
                line: 1,
                character: 11,
            },
        );
        assert!(json_items.iter().any(|i| i.label == "stringify"));
    }
}
