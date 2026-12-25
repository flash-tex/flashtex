// FlashTeX in VS Code: starts `flashtex lsp`, which does the work, and shows
// its live preview in a panel.

const { execFile } = require("node:child_process");
const { homedir } = require("node:os");
const { dirname } = require("node:path");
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

function program() {
  return vscode.workspace.getConfiguration("flashtex").get("path") || "flashtex";
}

/** What `flashtex …` prints; why not, when it fails. */
function printed(...args) {
  return new Promise((done, fail) => {
    execFile(program(), args, { timeout: 30000 }, (e, out, err) => {
      if (e?.code === "ENOENT") {
        return fail(new Error(`there is no "${program()}"`));
      }
      // (what an older program does not know, it answers with all it does)
      const why = err.includes("usage: ") ? "the flashtex program is too old for this" : err;
      return e ? fail(new Error(why.replace(/^flashtex: (new: )?/, "").trim() || e.message)) : done(out);
    });
  });
}

/** A paper to start from, in a folder that is asked for. */
async function newPaper() {
  const own = { label: "A folder of your own…", description: "a copy of its files" };
  const items = JSON.parse(await printed("new", "--json")).map(({ name, title, about }) => ({
    label: title,
    description: about,
    name,
  }));
  const chosen = await vscode.window.showQuickPick([...items, own], { title: "New Paper", placeHolder: "What is it?" });
  if (!chosen) {
    return;
  }
  let template = chosen.name;
  if (chosen === own) {
    const from = await vscode.window.showOpenDialog({ canSelectFiles: false, canSelectFolders: true, openLabel: "Copy It" });
    if (!from) {
      return;
    }
    template = from[0].fsPath;
  }
  const place = vscode.workspace.workspaceFolders?.[0]?.uri ?? vscode.Uri.file(homedir());
  const folder = await vscode.window.showSaveDialog({
    title: "A folder for the paper",
    saveLabel: "Make It",
    defaultUri: vscode.Uri.joinPath(place, `my-${chosen.name ?? "paper"}`),
  });
  if (!folder) {
    return;
  }
  await printed("new", template, folder.fsPath);
  const files = (await vscode.workspace.fs.readDirectory(folder)).map(([name]) => name);
  const main = files.includes("main.tex") ? "main.tex" : files.find((name) => name.endsWith(".tex"));
  if (main) {
    await vscode.window.showTextDocument(vscode.Uri.joinPath(folder, main));
  }
  if (!vscode.workspace.getWorkspaceFolder(folder)) {
    const open = "Open Its Folder";
    const what = await vscode.window.showInformationMessage(`FlashTeX made ${folder.fsPath}.`, open);
    if (what === open) {
      await vscode.commands.executeCommand("vscode.openFolder", folder);
    }
  }
}

/** The mode that is asked for in the settings, as an argument. */
function mode() {
  const name = vscode.workspace.getConfiguration("flashtex").get("mode");
  return name && name !== "auto" ? ["--mode", name] : [];
}

/** Installs what the paper loads and TeX Live lacks: in a terminal, which can
 * ask for a password. */
async function installMissing(main) {
  const file = vscode.Uri.parse(main);
  const args = ["missing", file.fsPath, "--install", ...mode()];
  const task = new vscode.Task(
    { type: "flashtex" },
    vscode.workspace.getWorkspaceFolder(file) ?? vscode.TaskScope.Workspace,
    "Install the missing packages",
    "FlashTeX",
    new vscode.ProcessExecution(program(), args, { cwd: dirname(file.fsPath) }),
    [],
  );
  task.presentationOptions = { focus: true, clear: true };
  let running;
  const ends = vscode.tasks.onDidEndTaskProcess(({ execution, exitCode }) => {
    if (execution === running || execution.task.name === task.name) {
      ends.dispose();
      // (the server knows only the files there were; the terminal says what
      // went wrong)
      if (exitCode === 0) {
        restart();
      }
    }
  });
  try {
    running = await vscode.tasks.executeTask(task);
  } catch (e) {
    ends.dispose();
    throw e;
  }
}

async function start() {
  const settings = vscode.workspace.getConfiguration("flashtex");
  const args = ["lsp", ...mode()];
  if (settings.get("tools") === false) {
    args.push("--no-tools");
  }
  const command = program();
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
        installs: true,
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
  return request({ command, arguments: args });
}

function request(params, stop) {
  if (!client?.isRunning()) {
    throw new Error("the language server is not running.");
  }
  return client.sendRequest("workspace/executeCommand", params, stop);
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

/** What can be made of the paper to give away, and what it is called while
 * it is made. */
const EXPORTS = {
  "flashtex.exportWeb": ["web", "Making a web page"],
  "flashtex.exportEbook": ["epub", "Making an e-book"],
  "flashtex.exportPages": ["pages", "Making a web page of the pages"],
  "flashtex.exportAccessible": ["accessible", "Making an accessible PDF"],
};

/** The file, made; or nothing, when it was stopped. */
async function make(to, title, uri, more = {}) {
  if (!uri) {
    throw new Error("Open a LaTeX file first.");
  }
  const args = [uri.toString(), { to, tell: false, ...more }];
  let stopped = false;
  const made = await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: `FlashTeX: ${title}`, cancellable: true },
    async (_, stop) => {
      try {
        return await request({ command: "flashtex.export", arguments: args }, stop);
      } catch (e) {
        stopped = stop.isCancellationRequested;
        if (!stopped) {
          throw e;
        }
      }
    },
  );
  return stopped ? undefined : made;
}

async function exportAs(to, title, uri = current(), more = {}) {
  const made = await make(to, title, uri, more);
  if (made) {
    await exported(made, () => exportAs(to, title, uri, { headerRows: 1 }));
  }
}

/** Says what was made, and what is to be seen to. */
async function exported({ uri, said, left }, withHeadings) {
  const file = vscode.Uri.parse(uri);
  const lines = [`FlashTeX wrote ${vscode.workspace.asRelativePath(file)}.`, ...said];
  if (left.length) {
    lines.push(`${left.length === 1 ? "1 thing is left" : `${left.length} things are left`} for you to do.`);
  }
  // (a file on another machine has no program here to open it)
  const open = "Open";
  const show = "Show What Is Left";
  const buttons = [...(left.length ? [show] : []), ...(vscode.env.remoteName ? [] : [open])];
  const say = said.length || left.length ? "showWarningMessage" : "showInformationMessage";
  const what = await vscode.window[say](lines.join(" "), ...buttons);
  if (what === open) {
    await vscode.env.openExternal(file);
  } else if (what === show) {
    await leftToDo(left, withHeadings);
  }
}

/** A list of what only the author can add; one chosen is gone to. Which cells
 * of a table are its headings is said right there. */
async function leftToDo(left, withHeadings) {
  const items = left.map(({ kind, message, uri, line, page }) => {
    const place = uri ? vscode.workspace.asRelativePath(vscode.Uri.parse(uri)) : page ? `page ${page}` : "";
    // (a line of the list is cut off: what to do goes under what it is)
    const [label, ...detail] = message.split(": ");
    if (kind === "table-headings") {
      return { label, detail: "Choose this if each table's first row is: it is exported again", description: place, withHeadings };
    }
    return {
      label,
      detail: detail.join(": ") || undefined,
      description: line === undefined ? place : `${place}:${line + 1}`,
      uri,
      line,
    };
  });
  const one = await vscode.window.showQuickPick(items, {
    title: "Left for you to do",
    placeHolder: "Choose one to go to its line",
    ignoreFocusOut: true,
    matchOnDetail: true,
  });
  if (one?.withHeadings) {
    await one.withHeadings();
  } else if (one?.uri) {
    const line = one.line ?? 0;
    const at = new vscode.Range(line, 0, line, 0);
    await vscode.window.showTextDocument(vscode.Uri.parse(one.uri), { viewColumn: sources, selection: at });
  }
}

/** The source as an archive to submit, proven by typesetting it. */
async function pack(uri = current(), more = {}) {
  const made = await make("pack", "Packaging the paper", uri, more);
  if (!made) {
    return;
  }
  const file = vscode.Uri.parse(made.uri);
  const { left } = made;
  const lines = [`FlashTeX wrote ${vscode.workspace.asRelativePath(file)}, and it typesets to the same pages.`];
  if (left.length) {
    lines.push(left.length === 1 ? "There is 1 thing to know." : `There are ${left.length} things to know.`);
  }
  const show = left.length === 1 ? "Show It" : "Show Them";
  const place = "Show the File";
  const buttons = [...(left.length ? [show] : []), ...(vscode.env.remoteName ? [] : [place])];
  const what = await vscode.window.showInformationMessage(lines.join(" "), ...buttons);
  if (what === place) {
    await vscode.commands.executeCommand("revealFileInOS", file);
  } else if (what === show) {
    const items = left.map(({ kind, message }) => {
      const [label, ...detail] = message.split(": ");
      const strip = kind === "comments";
      return { label, detail: strip ? "Choose this to package it without comments" : detail.join(": ") || undefined, strip };
    });
    const one = await vscode.window.showQuickPick(items, { title: "About the package", ignoreFocusOut: true, matchOnDetail: true });
    if (one?.strip) {
      await pack(uri, { stripComments: true });
    }
  }
}

/** The commits of the file's repository, the last first; none without Git. */
function commits(uri) {
  const args = ["-C", dirname(uri.fsPath), "log", "-n", "200", "--format=%H%x1f%s%x1f%cr"];
  return new Promise((done) => {
    execFile("git", args, { timeout: 10000, maxBuffer: 1 << 24 }, (e, out) => {
      const lines = e ? [] : out.split("\n").filter(Boolean);
      done(lines.map((line) => line.split("\x1f")).map(([id, subject, when]) => ({ id, subject, when })));
    });
  });
}

/** The PDF with what changed since another version marked, and the list. */
async function compare() {
  const uri = current();
  if (!uri) {
    throw new Error("Open a LaTeX file first.");
  }
  const file = { label: "Another file…", description: "its main .tex file" };
  const items = (await commits(uri)).map(({ id, subject, when }, n) => ({
    label: n ? subject : `The last commit: ${subject}`,
    description: `${id.slice(0, 8)}, ${when}`,
    id,
  }));
  const options = { title: "Compare With", placeHolder: "Which version?", matchOnDescription: true };
  const chosen = items.length ? await vscode.window.showQuickPick([...items, file], options) : file;
  if (!chosen) {
    return;
  }
  let since = { since: chosen.id };
  if (chosen === file) {
    const old = await vscode.window.showOpenDialog({
      title: "Compare With",
      openLabel: "Compare",
      filters: { LaTeX: ["tex", "ltx", "latex"] },
      defaultUri: vscode.Uri.joinPath(uri, ".."),
    });
    if (!old) {
      return;
    }
    since = { with: old[0].toString() };
  }
  const made = await make("compare", "Comparing the versions", uri, since);
  if (!made) {
    return;
  }
  const { changes, said } = made;
  const marked = vscode.Uri.parse(made.uri);
  const count = changes.length === 1 ? "1 change is" : `${changes.length} changes are`;
  const news = changes.length
    ? `${count} marked in ${vscode.workspace.asRelativePath(marked)}.`
    : "Nothing changed on the pages.";
  const show = "Show the Changes";
  const open = "Open the PDF";
  const buttons = changes.length ? [show, ...(vscode.env.remoteName ? [] : [open])] : [];
  const what = await vscode.window.showInformationMessage([news, ...said].join(" "), ...buttons);
  if (what === open) {
    await vscode.env.openExternal(marked);
  } else if (what === show) {
    walk(changes);
  }
}

/** The changes, each shown in the source as the list is gone through. */
function walk(changes) {
  const list = vscode.window.createQuickPick();
  list.title = "What changed";
  list.placeholder = "The arrow keys go from one to the next";
  list.ignoreFocusOut = true;
  list.matchOnDetail = true;
  list.matchOnDescription = true;
  list.items = changes.map(({ kind, old, new: now, uri, line, page }) => {
    const place = uri ? `${vscode.workspace.asRelativePath(vscode.Uri.parse(uri))}:${line + 1}` : `page ${page}`;
    return {
      label: `${kind[0].toUpperCase()}${kind.slice(1)}: ${now || old}`,
      detail: now && old ? `Was: ${old}` : undefined,
      description: place,
      uri,
      line,
    };
  });
  const go = async (preserveFocus) => {
    const one = list.activeItems[0];
    if (one?.uri) {
      const doc = await vscode.workspace.openTextDocument(vscode.Uri.parse(one.uri));
      const { range } = doc.lineAt(Math.min(one.line, doc.lineCount - 1));
      // (while the keys are the list's, the whole line, to be seen)
      const selection = preserveFocus ? range : new vscode.Range(range.start, range.start);
      const editor = await vscode.window.showTextDocument(doc, { viewColumn: sources, preserveFocus, selection });
      editor.revealRange(editor.selection, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
    }
  };
  list.onDidChangeActive(() => void go(true).catch(() => {}));
  list.onDidAccept(async () => {
    await go(false).catch(() => {});
    list.dispose();
  });
  list.onDidHide(() => list.dispose());
  list.show();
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
    ...Object.entries(EXPORTS).map(([name, [to, title]]) => command(name, told(() => exportAs(to, title)))),
    command("flashtex.compare", told(compare)),
    command("flashtex.pack", told(() => pack())),
    command("flashtex.newPaper", told(newPaper)),
    command("flashtex.installMissing", told(installMissing)),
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
