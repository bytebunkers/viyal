import * as vscode from 'vscode';
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
} from 'vscode-languageclient/node';

let client: LanguageClient | undefined;

export function activate(context: vscode.ExtensionContext): void {
  const config = vscode.workspace.getConfiguration('viyal');
  const command = config.get<string>('serverPath', 'viyal');

  const serverOptions: ServerOptions = {
    command,
    args: ['lsp'],
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [{ scheme: 'file', language: 'viyal' }],
    synchronize: {
      fileEvents: vscode.workspace.createFileSystemWatcher('**/*.vyl'),
    },
  };

  client = new LanguageClient(
    'viyalLanguageServer',
    'Viyal Language Server',
    serverOptions,
    clientOptions
  );

  context.subscriptions.push(client);
  client.start();
}

export function deactivate(): Thenable<void> | undefined {
  return client?.stop();
}
