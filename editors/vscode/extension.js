// FlashTeX in VS Code: starts `flashtex lsp`, which does the work, and shows
// its live preview in a panel.

const { execFile } = require("node:child_process");
const vscode = require("vscode");
const { LanguageClient, State } = require("vscode-languageclient/node");

const LANGUAGES = ["latex", "tex", "bibtex"];
const RELEASES = "https://github.com/flash-tex/flashtex/releases";

/** @type {LanguageClient | undefined} */
let client;
/** The preview, and the document it is of. */
let panel;
let shown;
/** The column sources are in: a click in the preview goes there. */
let sources = vscode.ViewColumn.One;
/** Starting and stopping, one after the other. */
let turn = Promise.resolve();

/** Whether the program is there: VS Code's own message says less. */
function answers(command) {
  return new Promise((done) => {
    execFile(command, ["--version"], { timeout: 10000 }, (e) => done(!e || e.code !== "ENOENT"));
  });
}

async function missing(command) {
  const get = "Get FlashTeX";
  const set = "Set Its Path";
  const what = await vscode.window.showErrorMessage(
    `There is no "${command}". The extension needs the flashtex command line and a TeX Live.`,
    get,
    set,
  );
  if (what === get) {
    vscode.env.openExternal(vscode.Uri.parse(RELEASES));
  } else if (what === set) {
    vscode.commands.executeCommand("workbench.action.openSettings", "flashtex.path");
  }
}

async function start() {
  const settings = vscode.workspace.getConfiguration("flashtex");
  const args = ["lsp"];
  const mode = settings.get("mode");
  if (mode && mode !== "auto") {
    args.push("--mode", mode);
  }
  if (settings.get("tools") === false) {
    args.push("--no-tools");
  }
  const command = settings.get("path") || "flashtex";
  if (!(await answers(command))) {
    // (not waited for: a restart would wait for the answer too)
    void missing(command);
    return;
  }
  client = new LanguageClient(
    "flashtex",
    "FlashTeX",
    { command, args },
    {
      documentSelector: LANGUAGES.map((language) => ({ scheme: "file", language })),
      initializationOptions: {
        pictures: true,
        proofread: settings.get("proofread") !== false,
        numbers: settings.get("numbers") !== false,
      },
      middleware: {
        window: {
          // (next to the preview, not over it)
          showDocument: async (what, next) => {
            const uri = vscode.Uri.parse(what.uri);
            if (what.external || uri.scheme !== "file") {
              return next(what);
            }
            const open = vscode.window.visibleTextEditors.find(
              (e) => e.document.uri.toString() === uri.toString(),
            );
            const { start, end } = what.selection;
            const editor = await vscode.window.showTextDocument(uri, {
              viewColumn: open?.viewColumn ?? sources,
              selection: new vscode.Range(start.line, start.character, end.line, end.character),
            });
            editor.revealRange(editor.selection, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
            return { success: true };
          },
        },
      },
    },
  );
  const mine = client;
  mine.onDidChangeState(({ newState }) => {
    // (the preview's address was the last server's)
    if (newState === State.Running && panel && shown && mine === client) {
      openPreview(shown).catch(() => {});
    }
  });
  await mine.start().catch(() => {});
}

function restart() {
  turn = turn.then(async () => {
    const old = client;
    client = undefined;
    await old?.dispose().catch(() => {});
    await start();
  });
  return turn;
}

/** The LaTeX file being edited, or the one the preview is of. */
function current() {
  const doc = vscode.window.activeTextEditor?.document;
  return doc && LANGUAGES.includes(doc.languageId) && doc.uri.scheme === "file" ? doc.uri : shown;
}

function run(command, ...args) {
  if (!client?.isRunning()) {
    throw new Error("the language server is not running.");
  }
  return client.sendRequest("workspace/executeCommand", { command, arguments: args });
}

/** Says what went wrong, instead of VS Code's "command failed". */
function told(what) {
  return async (...args) => {
    try {
      return await what(...args);
    } catch (e) {
      vscode.window.showErrorMessage(`FlashTeX: ${e.message}`);
    }
  };
}

/** Where the pages are shown. */
async function address(uri) {
  if (!uri) {
    throw new Error("Open a LaTeX file first.");
  }
  return run("flashtex.preview", uri.toString(), { open: false });
}

async function openPreview(uri) {
  const url = await address(uri);
  // (from a remote machine, the address it has here)
  const here = await vscode.env.asExternalUri(vscode.Uri.parse(url));
  shown = uri;
  if (!panel) {
    panel = vscode.window.createWebviewPanel(
      "flashtex.preview",
      "FlashTeX Preview",
      { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true },
      { enableScripts: true, retainContextWhenHidden: true },
    );
    panel.onDidDispose(() => {
      panel = undefined;
      shown = undefined;
    });
  }
  if (panel.address !== url) {
    panel.address = url;
    panel.webview.html = page(here);
  }
}

/** The preview's own page, in a frame: the panel adds nothing to it. */
function page(url) {
  const src = url.toString(true).replace(/[&"<>]/g, (c) => `&#${c.charCodeAt(0)};`);
  return `<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; frame-src ${url.scheme}://${url.authority}">
<style>html, body, iframe { margin: 0; padding: 0; border: 0; width: 100%; height: 100%; overflow: hidden; display: block; }</style>
</head>
<body><iframe src="${src}" title="The document's pages"></iframe></body>
</html>`;
}

async function goToPreview() {
  const editor = vscode.window.activeTextEditor;
  const uri = current();
  if (!editor || !uri) {
    throw new Error("Open a LaTeX file first.");
  }
  const { line, character } = editor.selection.active;
  await openPreview(uri);
  const place = { textDocument: { uri: uri.toString() }, position: { line, character } };
  await run("flashtex.showInPreview", place, { open: false });
}

/** To give a talk: a panel has no full screen, and opens no windows. */
async function openInBrowser() {
  await vscode.env.openExternal(vscode.Uri.parse(await address(current())));
}

async function buildPdf() {
  const uri = current();
  if (!uri) {
    throw new Error("Open a LaTeX file first.");
  }
  await run("flashtex.build", uri.toString());
}

function activate(context) {
  const column = (e) => {
    if (e?.document.uri.scheme === "file" && e.viewColumn) {
      sources = e.viewColumn;
    }
  };
  column(vscode.window.activeTextEditor);
  const command = vscode.commands.registerCommand;
  context.subscriptions.push(
    vscode.window.onDidChangeActiveTextEditor(column),
    command("flashtex.openPreview", told(() => openPreview(current()))),
    command("flashtex.goToPreview", told(goToPreview)),
    command("flashtex.openInBrowser", told(openInBrowser)),
    command("flashtex.buildPdf", told(buildPdf)),
    command("flashtex.restart", restart),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("flashtex")) {
        restart();
      }
    }),
  );
  return restart();
}

function deactivate() {
  return client?.dispose();
}

module.exports = { activate, deactivate };
