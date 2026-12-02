// Connects VS Code to the Forge3D editor, and helps with writing scripts.
const vscode = require('vscode');
const net = require('net');
const fs = require('fs');
const path = require('path');
const os = require('os');
const { spawn, execFile } = require('child_process');

const PORT = 7707;
// How long to wait for the editor to open: 100 tries, 20 seconds in all.
const START_TRIES = 100;
const TRY_EVERY_MS = 200;

// What is suggested after each word and a dot.
const API = {
  Debug: [
    'Log(value)',
    'LogWarning(value)',
    'LogError(value)',
    'Assert(condition,message)',
    'Watch(name,value)',
    'Break()',
    'DrawLine(from,to,color,seconds)',
    'DrawRay(start,direction,color,seconds)',
    'DrawSphere(center,radius,color,seconds)',
    'DrawBox(center,size,color,seconds)',
  ],
  transform: [
    'position',
    'localPosition',
    'eulerAngles',
    'localScale',
    'forward',
    'right',
    'up',
    'gameObject',
    'Translate(x,y,z)',
    'Rotate(x,y,z)',
    'LookAt(target)',
    'SetParent(transform)',
  ],
  gameObject: [
    'name',
    'activeSelf',
    'transform',
    'rigidbody',
    'light',
    'renderer',
    'SetActive(on)',
    'AddComponent(name)',
  ],
  rigidbody: ['velocity', 'useGravity', 'AddForce(force)', 'AddImpulse(impulse)'],
  light: ['intensity', 'range', 'color'],
  renderer: ['color', 'emission'],
  Input: [
    'GetKey(name)',
    'GetKeyDown(name)',
    'GetKeyUp(name)',
    'GetAxis(name)',
    'GetMouseButton(button)',
    'GetMouseButtonDown(button)',
    'mousePosition',
  ],
  GameObject: ['Find(name)', 'CreatePrimitive(name)'],
  Time: ['deltaTime', 'time'],
  Mathf: [
    'PI',
    'Sin(x)',
    'Cos(x)',
    'Abs(x)',
    'Sqrt(x)',
    'Min(a,b)',
    'Max(a,b)',
    'Clamp(x,min,max)',
    'Lerp(a,b,t)',
  ],
  Random: ['value', 'Range(min,max)'],
  Vector3: ['zero', 'one', 'up', 'right', 'forward', 'Distance(a,b)', 'Lerp(a,b,t)'],
};

// The engine writes down where it is each time it starts.
function findEditor() {
  const base = process.platform === 'win32' ? process.env.APPDATA : process.env.XDG_CONFIG_HOME;
  const folder = base || path.join(os.homedir(), '.config');
  try {
    const program = fs.readFileSync(path.join(folder, 'forge3d', 'engine'), 'utf8').trim();
    return fs.existsSync(program) ? program : undefined;
  } catch {
    return undefined;
  }
}

// Is a Forge3D editor waiting on this port?
function listening(port) {
  return new Promise((done) => {
    const s = net.connect(port, '127.0.0.1');
    s.once('connect', () => {
      s.destroy();
      done(true);
    });
    s.once('error', () => done(false));
  });
}

// Opens the project in a new editor, and waits until it can be connected to.
async function startEditor(config, port) {
  const program = config.program || findEditor();
  if (!program) throw new Error('Forge3D was not found. Open it once, then try again.');
  if (!config.project || !fs.existsSync(path.join(config.project, 'project.forge'))) {
    throw new Error('This folder is not a Forge3D project.');
  }

  let failed;
  const child = spawn(program, [config.project], {
    cwd: config.project,
    detached: true,
    stdio: 'ignore',
  });
  child.on('error', (error) => {
    failed = error.message;
  });
  child.on('exit', (code) => {
    failed = `The editor closed (code ${code}).`;
  });
  child.unref();

  for (let i = 0; i < START_TRIES && !failed && !(await listening(port)); i++) {
    await new Promise((resolve) => setTimeout(resolve, TRY_EVERY_MS));
  }
  if (failed) throw new Error(failed);
}

class DebugAdapterFactory {
  async createDebugAdapterDescriptor(session) {
    const config = session.configuration;
    const port = config.port || PORT;
    if (!(await listening(port))) {
      if (config.request === 'attach') throw new Error('The Forge3D editor is not open.');
      await startEditor(config, port);
    }
    return new vscode.DebugAdapterServer(port, '127.0.0.1');
  }
}

// Debug the project in the open folder, unless launch.json names another.
const configs = {
  resolveDebugConfiguration(folder, c) {
    if (!c.type)
      Object.assign(c, { name: 'Play game (debug scripts)', type: 'forge3d', request: 'launch' });
    if (!c.project && folder) c.project = folder.uri.fsPath;
    return c;
  },
};

function activate(context) {
  const problems = vscode.languages.createDiagnosticCollection('forge3d');
  const check = (doc) => {
    if (doc.languageId !== 'rhai' || doc.uri.scheme !== 'file') return;
    // Only run programs from folders the person trusts.
    const folder = vscode.workspace.getWorkspaceFolder(doc.uri);
    const program = vscode.workspace.isTrusted && folder && findEditor();
    if (!program) return;
    execFile(program, ['--check', doc.fileName], { timeout: 5000 }, (_, out) => {
      const m = /:(\d+):(\d+): error: (.*)$/m.exec(out || '');
      if (!m) return problems.delete(doc.uri);
      const line = Math.min(Math.max(m[1] - 1, 0), doc.lineCount - 1);
      const range = new vscode.Range(
        line,
        Math.max(m[2] - 1, 0),
        line,
        doc.lineAt(line).text.length,
      );
      problems.set(doc.uri, [new vscode.Diagnostic(range, m[3])]);
    });
  };
  const completion = {
    provideCompletionItems(doc, pos) {
      const before = doc.lineAt(pos).text.slice(0, pos.character);
      const kinds = vscode.CompletionItemKind;
      const owner = /(\w+)\.\w*$/.exec(before)?.[1];
      if (!owner) {
        return Object.keys(API).map((name) => {
          const kind = /^[A-Z]/.test(name) ? kinds.Class : kinds.Variable;
          return new vscode.CompletionItem(name, kind);
        });
      }
      if (!Object.hasOwn(API, owner)) return [];
      return API[owner].map((signature) => {
        const name = signature.split('(')[0];
        const isMethod = signature.includes('(');
        const item = new vscode.CompletionItem(name, isMethod ? kinds.Method : kinds.Property);
        item.detail = `${owner}.${signature}`;
        if (isMethod) {
          // Put the cursor between the brackets when there is something to fill in.
          const call = signature.endsWith('()') ? `${name}()` : `${name}($0)`;
          item.insertText = new vscode.SnippetString(call);
        }
        return item;
      });
    },
  };
  context.subscriptions.push(
    problems,
    vscode.debug.registerDebugConfigurationProvider('forge3d', configs),
    vscode.debug.registerDebugAdapterDescriptorFactory('forge3d', new DebugAdapterFactory()),
    vscode.languages.registerCompletionItemProvider('rhai', completion, '.'),
    vscode.workspace.onDidSaveTextDocument(check),
    vscode.workspace.onDidOpenTextDocument(check),
    vscode.workspace.onDidCloseTextDocument((d) => problems.delete(d.uri)),
  );
  vscode.workspace.textDocuments.forEach(check);
}

module.exports = { activate };
