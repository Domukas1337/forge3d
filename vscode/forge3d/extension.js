// Connects VS Code to the Forge3D editor, and helps with writing scripts.
const vscode = require('vscode');
const net = require('net');
const fs = require('fs');
const path = require('path');
const os = require('os');
const { spawn, execFile } = require('child_process');

const PORT = 7707;
const API = {
  Debug: 'Log(value) LogWarning(value) LogError(value) Assert(condition,message) Watch(name,value) Break() DrawLine(from,to,color,seconds) DrawRay(start,direction,color,seconds) DrawSphere(center,radius,color,seconds) DrawBox(center,size,color,seconds)',
  transform: 'position localPosition eulerAngles localScale forward right up gameObject Translate(x,y,z) Rotate(x,y,z) LookAt(target) SetParent(transform)',
  gameObject: 'name activeSelf transform rigidbody light renderer SetActive(on) AddComponent(name)',
  rigidbody: 'velocity useGravity AddForce(force) AddImpulse(impulse)',
  light: 'intensity range color',
  renderer: 'color emission',
  Input: 'GetKey(name) GetKeyDown(name) GetKeyUp(name) GetAxis(name) GetMouseButton(button) GetMouseButtonDown(button) mousePosition',
  GameObject: 'Find(name) CreatePrimitive(name)',
  Time: 'deltaTime time',
  Mathf: 'PI Sin(x) Cos(x) Abs(x) Sqrt(x) Min(a,b) Max(a,b) Clamp(x,min,max) Lerp(a,b,t)',
  Random: 'value Range(min,max)',
  Vector3: 'zero one up right forward Distance(a,b) Lerp(a,b,t)',
};

// The engine writes down where it is each time it starts.
function editor() {
  const base = process.platform === 'win32' ? process.env.APPDATA : process.env.XDG_CONFIG_HOME;
  try {
    const p = fs.readFileSync(path.join(base || path.join(os.homedir(), '.config'), 'forge3d', 'engine'), 'utf8').trim();
    return fs.existsSync(p) ? p : undefined;
  } catch { return undefined; }
}
function listening(port) {
  return new Promise(done => {
    const s = net.connect(port, '127.0.0.1');
    s.once('connect', () => { s.destroy(); done(true); });
    s.once('error', () => done(false));
  });
}

class Factory {
  async createDebugAdapterDescriptor(session) {
    const c = session.configuration;
    const port = c.port || PORT;
    if (!await listening(port)) {
      if (c.request === 'attach') throw new Error('The Forge3D editor is not open.');
      const program = c.program || editor();
      if (!program) throw new Error('Forge3D was not found. Open it once, then try again.');
      if (!c.project || !fs.existsSync(path.join(c.project, 'project.forge'))) throw new Error('This folder is not a Forge3D project.');
      let failed;
      const p = spawn(program, [c.project], { cwd: c.project, detached: true, stdio: 'ignore' });
      p.on('error', e => { failed = e.message; });
      p.on('exit', n => { failed = `The editor closed (code ${n}).`; });
      p.unref();
      for (let i = 0; i < 100 && !failed && !await listening(port); i++) await new Promise(r => setTimeout(r, 200));
      if (failed) throw new Error(failed);
    }
    return new vscode.DebugAdapterServer(port, '127.0.0.1');
  }
}

// Debug the project in the open folder, unless launch.json names another.
const configs = {
  resolveDebugConfiguration(folder, c) {
    if (!c.type) Object.assign(c, { name: 'Play game (debug scripts)', type: 'forge3d', request: 'launch' });
    if (!c.project && folder) c.project = folder.uri.fsPath;
    return c;
  },
};

function activate(context) {
  const problems = vscode.languages.createDiagnosticCollection('forge3d');
  const check = doc => {
    if (doc.languageId !== 'rhai' || doc.uri.scheme !== 'file') return;
    // Only run programs from folders the person trusts.
    const folder = vscode.workspace.getWorkspaceFolder(doc.uri);
    const program = vscode.workspace.isTrusted && folder && editor();
    if (!program) return;
    execFile(program, ['--check', doc.fileName], { timeout: 5000 }, (_, out) => {
      const m = /:(\d+):(\d+): error: (.*)$/m.exec(out || '');
      if (!m) return problems.delete(doc.uri);
      const line = Math.min(Math.max(m[1] - 1, 0), doc.lineCount - 1);
      const range = new vscode.Range(line, Math.max(m[2] - 1, 0), line, doc.lineAt(line).text.length);
      problems.set(doc.uri, [new vscode.Diagnostic(range, m[3])]);
    });
  };
  const completion = {
    provideCompletionItems(doc, pos) {
      const before = doc.lineAt(pos).text.slice(0, pos.character);
      const K = vscode.CompletionItemKind;
      const m = /(\w+)\.\w*$/.exec(before);
      if (!m) return Object.keys(API).map(n => new vscode.CompletionItem(n, /^[A-Z]/.test(n) ? K.Class : K.Variable));
      if (!Object.hasOwn(API, m[1])) return [];
      return API[m[1]].split(' ').map(t => {
        const name = t.split('(')[0];
        const item = new vscode.CompletionItem(name, t.includes('(') ? K.Method : K.Property);
        item.detail = `${m[1]}.${t}`;
        if (t.includes('(')) item.insertText = new vscode.SnippetString(t.endsWith('()') ? `${name}()` : `${name}($0)`);
        return item;
      });
    },
  };
  context.subscriptions.push(
    problems,
    vscode.debug.registerDebugConfigurationProvider('forge3d', configs),
    vscode.debug.registerDebugAdapterDescriptorFactory('forge3d', new Factory()),
    vscode.languages.registerCompletionItemProvider('rhai', completion, '.'),
    vscode.workspace.onDidSaveTextDocument(check),
    vscode.workspace.onDidOpenTextDocument(check),
    vscode.workspace.onDidCloseTextDocument(d => problems.delete(d.uri)),
  );
  vscode.workspace.textDocuments.forEach(check);
}
module.exports = { activate };
