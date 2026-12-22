// Un adaptateur DAP minimal pour Node : il lance le programme avec `--inspect-brk` et traduit le protocole
// de l'inspecteur (CDP) en Debug Adapter Protocol, sur l'entrée et la sortie standard.
// Aucune dépendance : le client WebSocket est celui de Node (22 et plus).
// Un script compilé (TypeScript…) est montré par ses sources, que donne sa carte de source.
'use strict';
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const { basename, dirname, resolve: join } = require('node:path');
const { pathToFileURL, fileURLToPath } = require('node:url');

let seq = 0;
let child = null;
let socket = null;
let cdpId = 0;
const cdpPending = new Map();
const scripts = new Map(); // scriptId -> url
const maps = new Map(); // url d'un script compilé -> sa carte de source
let searched = false; // le projet a été fouillé
const breakpoints = new Map(); // clé du chemin -> { path, wishes, ids, byUrl }
const references = new Map(); // variablesReference -> objectId
let nextReference = 1;
let frames = [];
let started = false; // le premier arrêt (« break on start ») n'est pas montré
let configured = false;
let directory = process.cwd();
let step = null; // le pas en cours
let skipped = 0; // les arrêts passés de suite, dans du code que le compilateur a ajouté
let exited = false;

function send(message) {
  const text = JSON.stringify(message);
  process.stdout.write(`Content-Length: ${Buffer.byteLength(text)}\r\n\r\n${text}`);
}
function respond(request, body = {}, error = null) {
  send({
    seq: ++seq, type: 'response', request_seq: request.seq, command: request.command,
    success: error === null, ...(error === null ? { body } : { message: error, body: { error: { format: error } } }),
  });
}
function emit(event, body = {}) {
  send({ seq: ++seq, type: 'event', event, body });
}
function output(text, category = 'stdout') {
  if (text) emit('output', { category, output: text });
}

function cdp(method, params = {}) {
  return new Promise((resolve, reject) => {
    if (!socket || socket.readyState !== 1) return reject(new Error('inspecteur indisponible'));
    const id = ++cdpId;
    cdpPending.set(id, { resolve, reject });
    socket.send(JSON.stringify({ id, method, params }));
  });
}

function show(value) {
  if (!value) return 'undefined';
  switch (value.type) {
    case 'string': return JSON.stringify(value.value);
    case 'undefined': return 'undefined';
    case 'number': return value.unserializableValue ?? String(value.value);
    case 'boolean': return String(value.value);
    case 'bigint': return value.unserializableValue ?? String(value.value);
    default:
      if (value.subtype === 'null') return 'null';
      return (value.description ?? value.className ?? value.type).split('\n')[0];
  }
}
function reference(value) {
  if (value && value.objectId && value.type !== 'string') {
    const id = nextReference++;
    references.set(id, value.objectId);
    return id;
  }
  return 0;
}

function finish(code) {
  if (exited) return;
  exited = true;
  emit('exited', { exitCode: code ?? 0 });
  emit('terminated');
  setTimeout(() => process.exit(0), 50);
}

async function launch(request) {
  const { program, cwd, args = [] } = request.arguments;
  directory = cwd || directory;
  child = spawn(process.execPath, ['--inspect-brk=0', program, ...args], {
    cwd: cwd || process.cwd(), stdio: ['ignore', 'pipe', 'pipe'],
  });
  child.stdout.on('data', (data) => output(data.toString()));
  // « close » et non « exit » : il vient après la dernière lecture de la sortie, qui sinon se perd.
  child.on('close', (code) => finish(code));
  let banner = '';
  let connected = false;
  child.stderr.on('data', async (data) => {
    const text = data.toString();
    // À la fin du programme, Node attend que le débogueur se déconnecte avant de quitter.
    if (/Waiting for the debugger to disconnect/.test(text) && socket) socket.close();
    if (connected) return output(filterBanner(text), 'stderr');
    banner += text;
    const found = banner.match(/ws:\/\/[^\s]+/);
    if (!found) return;
    connected = true;
    output(filterBanner(banner), 'stderr');
    try {
      await attach(found[0]);
      respond(request);
      emit('initialized');
    } catch (error) {
      respond(request, {}, String(error.message ?? error));
    }
  });
}
function filterBanner(text) {
  return text
    .split('\n')
    .filter((l) => !/Debugger listening|For help, see|Debugger attached|Waiting for the debugger/.test(l))
    .join('\n');
}

function attach(url) {
  return new Promise((resolve, reject) => {
    socket = new WebSocket(url);
    socket.onerror = () => reject(new Error('connexion à l\'inspecteur impossible'));
    socket.onclose = () => finish(0);
    socket.onmessage = (message) => onCdp(JSON.parse(message.data));
    socket.onopen = async () => {
      try {
        await cdp('Runtime.enable');
        await cdp('Debugger.enable');
        // Un pas ne s'arrête pas dans les rouages de Node.
        await cdp('Debugger.setBlackboxPatterns', { patterns: ['^node:'] });
        resolve();
      } catch (error) { reject(error); }
    };
  });
}

function onCdp(message) {
  if (message.id) {
    const waiting = cdpPending.get(message.id);
    cdpPending.delete(message.id);
    if (!waiting) return;
    return message.error ? waiting.reject(new Error(message.error.message)) : waiting.resolve(message.result);
  }
  const { method, params } = message;
  if (method === 'Debugger.scriptParsed') {
    scripts.set(params.scriptId, params.url);
    // Pas trouvé en fouillant le projet (un paquet voisin, du code compilé en mémoire) : ce qu'il exécute en se chargeant a pu
    // tourner avant que ses points d'arrêt soient posés.
    const map = maps.has(params.url) ? undefined : readMap(params);
    if (map) {
      maps.set(params.url, map);
      for (const wanted of breakpoints.values()) place(params.url, map, wanted).catch(() => {});
    }
  } else if (method === 'Debugger.paused') paused(params);
  else if (method === 'Debugger.resumed') emit('continued', { threadId: 1, allThreadsContinued: true });
  // La console passe déjà par la sortie standard du programme : ne pas la montrer deux fois.
}

const BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

/// La carte de source d'un script : ses fichiers, en chemins du disque. Celles des paquets installés sont ignorées : leurs
/// sources ne sont en général pas livrées.
function readMap({ url, sourceMapURL }) {
  if (!sourceMapURL || !url.startsWith('file:') || url.includes('/node_modules/')) return undefined;
  try {
    let at = fileURLToPath(url);
    let text;
    if (sourceMapURL.startsWith('data:')) {
      const comma = sourceMapURL.indexOf(',');
      const data = sourceMapURL.slice(comma + 1);
      text = sourceMapURL.slice(0, comma).endsWith(';base64') ? Buffer.from(data, 'base64').toString() : decodeURIComponent(data);
    } else {
      at = fileURLToPath(new URL(sourceMapURL, url));
      text = fs.readFileSync(at, 'utf8');
    }
    const map = JSON.parse(text);
    if (typeof map.mappings !== 'string') return undefined;
    const files = map.sources.map((source) => sourcePath(source, map.sourceRoot ?? '', dirname(at)));
    return { files, keys: files.map((file) => file && key(file)), mappings: map.mappings, lines: null };
  } catch { return undefined; }
}
/// Les scripts compilés du projet, lus avant qu'ils tournent : Node n'attend pas le débogueur quand il en charge un.
function searchProject() {
  if (searched) return;
  searched = true;
  const folders = [fs.realpathSync(directory)];
  for (let left = 20000; folders.length && left > 0;) {
    const folder = folders.pop();
    let entries = [];
    try { entries = fs.readdirSync(folder, { withFileTypes: true }); } catch { /* illisible */ }
    for (const entry of entries) {
      left--;
      const path = join(folder, entry.name);
      if (entry.isDirectory()) {
        if (entry.name !== 'node_modules' && !entry.name.startsWith('.')) folders.push(path);
      } else if (/\.[cm]?js$/.test(entry.name)) {
        try {
          const sourceMapURL = /\/\/# sourceMappingURL=(\S+)\s*$/.exec(fs.readFileSync(path, 'utf8'))?.[1];
          const url = pathToFileURL(path).href;
          const map = readMap({ url, sourceMapURL });
          if (map) maps.set(url, map);
        } catch { /* illisible */ }
      }
    }
  }
}
function sourcePath(source, root, folder) {
  if (!source) return undefined;
  if (source.startsWith('file:')) return fileURLToPath(source);
  // Webpack nomme ses sources `webpack://projet/./src/main.ts`, depuis le dossier du projet.
  const packed = /^webpack:\/\/[^/]*\/(.*)$/.exec(source);
  if (packed) return join(directory, packed[1].replace(/\?.*$/, ''));
  if (root.startsWith('file:')) root = fileURLToPath(root);
  return join(folder, root, source);
}
/// Un même fichier s'écrit de plusieurs façons sous Windows : majuscules, `/` ou `\`.
function key(path) { return process.platform === 'win32' ? join(path).toLowerCase() : path; }

/// Les segments de chaque ligne du code compilé : [colonne, fichier, ligne, colonne], ou [colonne] pour ce que le compilateur
/// a ajouté. Lus à la première demande.
function linesOf(map) {
  if (map.lines) return map.lines;
  let file = 0, line = 0, column = 0;
  map.lines = map.mappings.split(';').map((text) => {
    let generated = 0;
    return text.split(',').filter(Boolean).map((segment) => {
      const values = [];
      let value = 0, shift = 0;
      for (const char of segment) {
        const digit = BASE64.indexOf(char);
        value += (digit & 31) * 2 ** shift;
        if (digit & 32) { shift += 5; continue; }
        values.push(value % 2 ? -(value - 1) / 2 : value / 2);
        value = 0; shift = 0;
      }
      generated += values[0];
      if (values.length < 4) return [generated];
      file += values[1]; line += values[2]; column += values[3];
      return [generated, file, line, column];
    });
  });
  return map.lines;
}

/// Où montrer un endroit du code qui tourne. `added` : le compilateur l'a ajouté, aucune source ne le contient.
function placeOf({ scriptId, lineNumber, columnNumber = 0 }) {
  const url = scripts.get(scriptId) ?? '';
  const map = maps.get(url);
  if (map) {
    const segments = linesOf(map)[lineNumber] ?? [];
    const found = segments.findLast((s) => s[0] <= columnNumber) ?? segments[0];
    if (found?.length > 1 && map.files[found[1]]) return { path: map.files[found[1]], line: found[2] + 1, column: found[3] + 1 };
  }
  return { path: pathOf(url), line: lineNumber + 1, column: columnNumber + 1, added: Boolean(map) };
}

/// Pose les points d'arrêt d'un fichier dans un script compilé ; rend les lignes où ils tombent, la suivante qui a du code.
async function place(url, map, wanted) {
  const file = map.keys.indexOf(key(wanted.path));
  if (file < 0) return;
  // Un script compilé en mémoire porte l'adresse de sa source, mais pas ses lignes.
  if (key(pathOf(url)) === key(wanted.path)) await forget(wanted.byUrl.splice(0));
  for (const wish of wanted.wishes) {
    let best = null;
    linesOf(map).forEach((segments, row) => {
      for (const [column, source, line] of segments) {
        if (source === file && line >= wish.line - 1 && (!best || line < best.line)) best = { row, column, line };
      }
    });
    if (!best) continue;
    wish.at = best.line + 1;
    try {
      const { breakpointId } = await cdp('Debugger.setBreakpointByUrl', {
        lineNumber: best.row, columnNumber: best.column, urlRegex: `^${escapeRegex(url)}$`,
        ...(wish.condition ? { condition: wish.condition } : {}),
      });
      wanted.ids.push(breakpointId);
    } catch { /* déjà posé au même endroit */ }
  }
  // Une demande plus récente a pu remplacer celle-ci pendant la pose.
  if (breakpoints.get(key(wanted.path)) !== wanted) await forget(wanted.ids.splice(0));
}
async function forget(ids) {
  for (const breakpointId of ids) await cdp('Debugger.removeBreakpoint', { breakpointId }).catch(() => {});
}

function paused(params) {
  const byBreakpoint = (params.hitBreakpoints ?? []).length > 0;
  // Le premier arrêt est celui de `--inspect-brk` : on le saute, sauf si une ligne s'y trouve.
  if (!started && !byBreakpoint && params.reason !== 'exception') {
    started = true;
    return void cdp('Debugger.resume').catch(() => {});
  }
  started = true;
  // Un pas qui tombe dans ce que le compilateur a ajouté continue jusqu'au code du projet.
  if (step && !byBreakpoint && skipped < 50 && placeOf(params.callFrames[0].location).added) {
    skipped++;
    return void cdp(step === 'Debugger.stepInto' ? 'Debugger.stepOut' : step).catch(() => {});
  }
  frames = params.callFrames;
  references.clear();
  const reason = byBreakpoint ? 'breakpoint' : params.reason === 'exception' ? 'exception' : 'step';
  emit('stopped', { reason, threadId: 1, allThreadsStopped: true });
}
function resume(method) {
  step = method === 'Debugger.resume' ? null : method;
  skipped = 0;
  cdp(method).catch(() => {});
}

function pathOf(url) {
  try { return url.startsWith('file:') ? fileURLToPath(url) : undefined; } catch { return undefined; }
}
function escapeRegex(text) { return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'); }

async function setBreakpoints(request) {
  const { source: { path }, breakpoints: wishes = [] } = request.arguments;
  const before = breakpoints.get(key(path));
  const wanted = { path, wishes: wishes.map((wish) => ({ ...wish })), ids: [], byUrl: [] };
  breakpoints.set(key(path), wanted);
  if (before) await forget([...before.ids.splice(0), ...before.byUrl.splice(0)]);
  for (const wish of wanted.wishes) {
    try {
      const set = await cdp('Debugger.setBreakpointByUrl', {
        lineNumber: wish.line - 1,
        urlRegex: escapeRegex(pathToFileURL(path).href),
        ...(wish.condition ? { condition: wish.condition } : {}),
      });
      wanted.byUrl.push(set.breakpointId);
      wish.set = true;
    } catch { wish.set = false; }
  }
  if (!/\.[cm]?js$/.test(path)) searchProject();
  for (const [url, map] of [...maps]) await place(url, map, wanted);
  respond(request, { breakpoints: wanted.wishes.map(({ line, at, set }) => ({ verified: set, line: at ?? line })) });
}

function scopeName(type) {
  return { local: 'Locales', closure: 'Fermeture', block: 'Bloc', global: 'Globales', script: 'Script', with: 'With', catch: 'Catch', module: 'Module' }[type] ?? type;
}

async function handle(request) {
  const args = request.arguments ?? {};
  try {
    switch (request.command) {
      case 'initialize':
        return respond(request, { supportsConfigurationDoneRequest: true, supportsConditionalBreakpoints: true, supportsEvaluateForHovers: true });
      case 'launch': return await launch(request);
      case 'setBreakpoints': return await setBreakpoints(request);
      case 'setExceptionBreakpoints': return respond(request);
      case 'configurationDone':
        configured = true;
        respond(request);
        return void cdp('Runtime.runIfWaitingForDebugger').catch(() => {});
      case 'threads': return respond(request, { threads: [{ id: 1, name: 'main' }] });
      case 'stackTrace': {
        // Les fonctions internes de Node (`node:…`) ne disent rien du programme : on ne les montre pas.
        const list = frames
          .map((frame, id) => ({ frame, id, url: scripts.get(frame.location.scriptId) ?? '' }))
          .filter(({ url }) => !url.startsWith('node:'))
          .slice(0, args.levels ?? 50)
          .map(({ frame, id }) => {
            const { path, line, column } = placeOf(frame.location);
            return {
              id, name: frame.functionName || '(anonyme)', line, column,
              ...(path ? { source: { path, name: basename(path) } } : {}),
            };
          });
        return respond(request, { stackFrames: list, totalFrames: list.length });
      }
      case 'scopes': {
        const frame = frames[args.frameId];
        const scopes = (frame?.scopeChain ?? []).filter((s) => s.type !== 'global').map((scope) => ({
          name: scopeName(scope.type), variablesReference: reference(scope.object), expensive: false,
        }));
        return respond(request, { scopes });
      }
      case 'variables': {
        const objectId = references.get(args.variablesReference);
        if (!objectId) return respond(request, { variables: [] });
        const { result } = await cdp('Runtime.getProperties', { objectId, ownProperties: true, accessorPropertiesOnly: false });
        const variables = result
          .filter((p) => p.value || p.get)
          .map((p) => ({ name: p.name, value: p.value ? show(p.value) : '(accesseur)', variablesReference: reference(p.value) }));
        return respond(request, { variables });
      }
      case 'evaluate': {
        const frame = frames[args.frameId ?? 0];
        const call = frame
          ? cdp('Debugger.evaluateOnCallFrame', { callFrameId: frame.callFrameId, expression: args.expression })
          : cdp('Runtime.evaluate', { expression: args.expression });
        const { result, exceptionDetails } = await call;
        if (exceptionDetails) return respond(request, {}, exceptionDetails.exception?.description?.split('\n')[0] ?? exceptionDetails.text);
        return respond(request, { result: show(result), variablesReference: reference(result) });
      }
      case 'continue': respond(request, { allThreadsContinued: true }); return void resume('Debugger.resume');
      case 'next': respond(request); return void resume('Debugger.stepOver');
      case 'stepIn': respond(request); return void resume('Debugger.stepInto');
      case 'stepOut': respond(request); return void resume('Debugger.stepOut');
      case 'pause': respond(request); return void cdp('Debugger.pause');
      case 'disconnect':
        respond(request);
        if (child) child.kill();
        return void setTimeout(() => process.exit(0), 50);
      default: return respond(request);
    }
  } catch (error) {
    respond(request, {}, String(error.message ?? error));
  }
}

let buffer = Buffer.alloc(0);
process.stdin.on('data', (data) => {
  buffer = Buffer.concat([buffer, data]);
  for (;;) {
    const end = buffer.indexOf('\r\n\r\n');
    if (end < 0) return;
    const length = Number(/Content-Length: (\d+)/i.exec(buffer.slice(0, end).toString())?.[1]);
    if (!length || buffer.length < end + 4 + length) return;
    const body = buffer.slice(end + 4, end + 4 + length).toString();
    buffer = buffer.slice(end + 4 + length);
    handle(JSON.parse(body));
  }
});
process.stdin.on('end', () => { if (child) child.kill(); process.exit(0); });
process.on('exit', () => { if (child && !child.killed) child.kill(); });
