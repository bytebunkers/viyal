use crate::{diagnostics, intelligence};
use lsp_server::{Connection, Message, Response};
use lsp_types::{
    CompletionParams, CompletionResponse, DidChangeTextDocumentParams, DidOpenTextDocumentParams,
    DocumentFormattingParams, GotoDefinitionParams, GotoDefinitionResponse, HoverParams, Url,
    notification::{DidChangeTextDocument, DidOpenTextDocument, Notification},
    request::{Completion, Formatting, GotoDefinition, HoverRequest, Request},
};
use std::collections::HashMap;
use std::error::Error;

pub fn main_loop(
    connection: Connection,
    _initialization_params: serde_json::Value,
) -> Result<(), Box<dyn Error + Sync + Send>> {
    eprintln!("starting main loop");
    let mut documents: HashMap<Url, String> = HashMap::new();

    for msg in &connection.receiver {
        match msg {
            Message::Request(req) => {
                if connection.handle_shutdown(&req)? {
                    return Ok(());
                }
                match req.method.as_str() {
                    HoverRequest::METHOD => {
                        let params: HoverParams = serde_json::from_value(req.params).unwrap();
                        let uri = &params.text_document_position_params.text_document.uri;
                        let pos = params.text_document_position_params.position;
                        let result = documents
                            .get(uri)
                            .and_then(|text| intelligence::provide_hover(text, pos));
                        let resp = Response::new_ok(req.id, result);
                        connection.sender.send(Message::Response(resp))?;
                    }
                    Completion::METHOD => {
                        let params: CompletionParams = serde_json::from_value(req.params).unwrap();
                        let uri = &params.text_document_position.text_document.uri;
                        let pos = params.text_document_position.position;
                        let items = documents
                            .get(uri)
                            .map(|text| intelligence::provide_completion(text, pos))
                            .unwrap_or_default();
                        let resp = Response::new_ok(req.id, Some(CompletionResponse::Array(items)));
                        connection.sender.send(Message::Response(resp))?;
                    }
                    GotoDefinition::METHOD => {
                        let params: GotoDefinitionParams =
                            serde_json::from_value(req.params).unwrap();
                        let uri = params.text_document_position_params.text_document.uri;
                        let pos = params.text_document_position_params.position;
                        let loc = documents
                            .get(&uri)
                            .and_then(|text| intelligence::provide_definition(text, uri.clone(), pos));
                        let result = loc.map(GotoDefinitionResponse::Scalar);
                        let resp = Response::new_ok(req.id, result);
                        connection.sender.send(Message::Response(resp))?;
                    }
                    Formatting::METHOD => {
                        let params: DocumentFormattingParams =
                            serde_json::from_value(req.params).unwrap();
                        let uri = &params.text_document.uri;
                        let edits = documents
                            .get(uri)
                            .and_then(|text| intelligence::provide_formatting(text));
                        let resp = Response::new_ok(req.id, edits);
                        connection.sender.send(Message::Response(resp))?;
                    }
                    _ => {}
                }
            }
            Message::Response(_resp) => {}
            Message::Notification(not) => match not.method.as_str() {
                DidOpenTextDocument::METHOD => {
                    let params: DidOpenTextDocumentParams =
                        serde_json::from_value(not.params).unwrap();
                    let uri = params.text_document.uri;
                    let text = params.text_document.text;
                    documents.insert(uri.clone(), text.clone());
                    diagnostics::publish_diagnostics(&connection, uri, text);
                }
                DidChangeTextDocument::METHOD => {
                    let params: DidChangeTextDocumentParams =
                        serde_json::from_value(not.params).unwrap();
                    let uri = params.text_document.uri;
                    if let Some(change) = params.content_changes.first() {
                        let text = change.text.clone();
                        documents.insert(uri.clone(), text.clone());
                        diagnostics::publish_diagnostics(&connection, uri, text);
                    }
                }
                _ => {}
            },
        }
    }
    Ok(())
}
