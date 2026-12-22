// Un adaptateur DAP minimal pour Node : il lance le programme avec `--inspect-brk` et traduit le protocole
// de l'inspecteur (CDP) en Debug Adapter Protocol, sur l'entrée et la sortie standard.
// Pour une application web, il lance son serveur de développement puis Chrome, qui parle le même protocole, par un tube :
// aucun port de débogage n'est ouvert.
// Aucune dépendance : le client WebSocket est celui de Node (22 et plus).
// Un script compilé (TypeScript…) est montré par ses sources, que donne sa carte de source.
'use strict';
const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const { connect, createServer } = require('node:net');
const { basename, delimiter, dirname, isAbsolute, relative, resolve: join } = require('node:path');
const { pathToFileURL, fileURLToPath } = require('node:url');

let seq = 0;
let child = null;
let socket = null;
let wire = null; // envoie un message à l'inspecteur
let inBrowser = false;
let inTest = false; // le programme est un outil de test : le code débogué tourne souvent dans un processus qu'il lance
let browser = null;
let server = null; // le serveur de développement
let page = null; // la session de l'onglet
let address = null; // celle de l'application
let cdpId = 0;
const cdpPending = new Map();
const scripts = new Map(); // scriptId -> url
const maps = new Map(); // script compilé -> sa carte de source ; par son url sous Node, par son scriptId dans Chrome, où un
// même fichier est rechargé avec d'autres lignes
const loading = new Map(); // scriptId -> la lecture de sa carte et la pose de ses points d'arrêt
let searched = false; // le projet a été fouillé
const breakpoints = new Map(); // clé du chemin -> { path, wishes, ids, byUrl }
const spots = new Map(); // point d'arrêt posé dans un script compilé -> la ligne de source qu'il vise
let spot = null; // celle de l'arrêt en cours
const gone = new Set(); // les points d'arrêt retirés : le programme a pu en atteindre un entre-temps
const references = new Map(); // variablesReference -> objectId
const locals = new Map(); // variablesReference des variables locales -> { objects, receiver, outer }
let nextReference = 1;
let frames = [];
let started = false; // le premier arrêt (« break on start ») n'est pas montré
let configured = false;
let held = null; // l'arrêt d'une page de test survenu avant que les points d'arrêt soient posés
let onPage = null; // attend la page où Vitest fait tourner le test
let directory = process.cwd();
let step = null; // le pas en cours
let entering = null; // la ligne d'où « Entrer » est parti, dans un test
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

function cdp(method, params = {}, sessionId = page) {
  return new Promise((resolve, reject) => {
    if (!wire) return reject(new Error('inspecteur indisponible'));
    const id = ++cdpId;
    cdpPending.set(id, { resolve, reject });
    wire(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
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
  wire = null;
  emit('exited', { exitCode: code ?? 0 });
  emit('terminated');
  setTimeout(() => process.exit(0), 50);
}

async function launch(request) {
  const { program, cwd, args = [], options = [], env = {}, before } = request.arguments;
  directory = cwd || directory;
  if (before) {
    try { await runBefore(before); } catch (error) {
      respond(request, {}, String(error.message ?? error));
      return stopAll();
    }
  }
  const variables = { ...process.env, ...env };
  // `null` retire une variable.
  for (const name in env) if (env[name] === null) delete variables[name];
  child = spawn(process.execPath, ['--inspect-brk=0', ...options, program, ...args], {
    cwd: cwd || process.cwd(), env: variables, stdio: ['ignore', 'pipe', 'pipe'],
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
/// Chargé dans chaque processus de l'outil de test. Celui où Vitest ouvre l'inspecteur laisse le système choisir un port libre,
/// et le navigateur qu'il lance prend `port` : le sien est fixe, et `ng test` ne permet pas d'en changer. Mocha, lui, oublie
/// `--inspect-brk` quand sa configuration a des `node-option` : le processus de ses tests l'ouvre alors ici.
const inTestProcess = (port) => `--import=data:text/javascript,${encodeURIComponent(String.raw`
import inspector from 'node:inspector';
import processes from 'node:child_process';
const { open } = inspector;
inspector.open = (port, ...rest) => open(0, ...rest);
const { spawn } = processes;
const moved = (arg) => (arg === '--remote-debugging-port=9229' ? '--remote-debugging-port=PORT' : arg);
processes.spawn = (program, args, ...rest) => spawn(program, Array.isArray(args) ? args.map(moved) : args, ...rest);
if (/[\\/]mocha[\\/]lib[\\/]cli[\\/]cli\.[cm]?js$/.test(process.argv[1]) && !inspector.url()) open(0, '127.0.0.1', true);
`.replace('PORT', port))}`;

/// Vitest compterait le temps passé à l'arrêt dans le délai de ses tests ; `ng test` ne permet pas de le couper.
const NO_TIMEOUT = `{
  const config = globalThis.__vitest_worker__?.config;
  if (config) config.testTimeout = config.hookTimeout = 0;
}`;

/// Lance un test avec l'outil du projet, et rejoint le processus où il tourne.
async function launchTest(request) {
  const { program, cwd, args = [], options = [], port: ask } = request.arguments;
  inTest = true;
  directory = cwd || directory;
  const port = await freePort();
  // Le port d'origine, pour un navigateur que Vitest ne lance pas lui-même ; s'il répond déjà, c'est un autre programme.
  const ports = await answers('http://127.0.0.1:9229') ? [port] : [port, 9229];
  const chosen = ask ? [`--inspect-brk=127.0.0.1:${port}`] : [];
  server = spawnServer(process.execPath, [...options, program, ...args, ...chosen], directory, {
    NODE_OPTIONS: `${process.env.NODE_OPTIONS ?? ''} ${inTestProcess(port)}`.trim(),
  });
  server.stdin.end();
  let said = '';
  let connected = false;
  const listen = (category) => async (data) => {
    const text = data.toString();
    output(filterBanner(text), category);
    if (/Waiting for the debugger to disconnect/.test(text) && socket) socket.close();
    if (connected) return;
    said += text;
    // Un processus de Node donne une adresse complète ; un navigateur, son port seulement.
    const found = /Debugger listening on (ws:\/\/[^\s/]+(\/\S+)?)\s/.exec(said);
    if (!found) return;
    connected = true;
    try {
      if (found[2]) await attach(found[1]);
      else await attachPage(ports);
      await cdp('Debugger.setInstrumentationBreakpoint', { instrumentation: 'beforeScriptWithSourceMapExecution' });
      respond(request);
      emit('initialized');
    } catch (error) {
      respond(request, {}, String(error.message ?? error));
      stopAll();
    }
  };
  server.stdout.on('data', listen('stdout'));
  server.stderr.on('data', listen('stderr'));
  server.on('error', (error) => respond(request, {}, String(error.message)));
  server.on('close', (code) => {
    server = null;
    if (connected) return finish(code);
    respond(request, {}, `l'outil de test s'est arrêté avec le code ${code}, sans processus à déboguer`);
  });
}
function freePort() {
  return new Promise((resolve, reject) => {
    const probe = createServer();
    probe.on('error', reject);
    probe.listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
}
/// Rejoint la page où Vitest fait tourner le test, dans le navigateur ouvert sur l'un de ces ports. Vitest arrête lui-même le
/// test à sa première ligne : il y a le temps de poser les points d'arrêt.
async function attachPage(ports) {
  let url;
  for (const start = Date.now(); !url; await new Promise((resolve) => setTimeout(resolve, 50))) {
    if (!server) throw new Error("l'outil de test s'est arrêté avant d'ouvrir son navigateur");
    if (Date.now() - start > 60000) throw new Error("le navigateur du test ne répond pas : seuls Chrome, Edge et Chromium se déboguent");
    for (const port of ports) {
      url ??= await fetch(`http://127.0.0.1:${port}/json/version`).then((r) => r.json()).then((v) => v.webSocketDebuggerUrl, () => undefined);
    }
  }
  inBrowser = true;
  const found = new Promise((resolve) => { onPage = resolve; });
  await connectTo(url);
  await cdp('Target.setDiscoverTargets', { discover: true });
  const target = await found;
  address = target.url;
  ({ sessionId: page } = await cdp('Target.attachToTarget', { targetId: target.targetId, flatten: true }));
  await cdp('Runtime.enable');
  await cdp('Debugger.enable');
  await cdp('Debugger.setBlackboxPatterns', { patterns: [INSTALLED.source] });
}
function filterBanner(text) {
  return text
    .split('\n')
    .filter((l) => !/Debugger listening|For help, see|Debugger attached|Waiting for the debugger/.test(l))
    .join('\n');
}

function connectTo(url) {
  return new Promise((resolve, reject) => {
    socket = new WebSocket(url);
    socket.onerror = () => reject(new Error('connexion à l\'inspecteur impossible'));
    // Un test se finit avec son outil, qui donne encore le bilan.
    socket.onclose = () => { if (inTest) wire = null; else finish(0); };
    socket.onmessage = (message) => onCdp(JSON.parse(message.data));
    socket.onopen = () => {
      wire = (text) => { if (socket.readyState === 1) socket.send(text); };
      resolve();
    };
  });
}
async function attach(url) {
  await connectTo(url);
  // Sans `Runtime.enable`, dont rien ici n'a besoin : il fait planter Node 26 dans du code chargé par `tsx`.
  await cdp('Debugger.enable');
  // Un pas ne s'arrête pas dans les rouages de Node.
  await cdp('Debugger.setBlackboxPatterns', { patterns: inTest ? ['^node:', INSTALLED.source] : ['^node:'] });
}

/// Lance le serveur de développement, puis Chrome sur un onglet vide. L'application n'y est ouverte qu'une fois les points
/// d'arrêt posés.
async function launchBrowser(request) {
  const { browser: program, profile, script, url, before, cwd, options = [] } = request.arguments;
  inBrowser = started = true;
  directory = fs.realpathSync(cwd);
  try {
    address = url ? await openSite(url, before) : await startServer(script);
    browser = spawn(program, [
      '--remote-debugging-pipe', `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check',
      '--disable-background-networking', '--disable-component-update', '--disable-sync',
      // Ce profil ne garde rien d'assez précieux pour demander le trousseau.
      '--use-mock-keychain', '--password-store=basic', ...options, 'about:blank',
    ], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
    await new Promise((resolve, reject) => {
      browser.on('spawn', resolve);
      browser.on('error', reject);
    });
    browser.on('close', () => finish(0));
    browser.stdio[3].on('error', () => {});
    wire = (text) => browser.stdio[3].write(`${text}\0`);
    let received = Buffer.alloc(0);
    browser.stdio[4].on('data', (data) => {
      received = Buffer.concat([received, data]);
      for (let end; (end = received.indexOf(0)) >= 0;) {
        const text = received.subarray(0, end).toString();
        received = received.subarray(end + 1);
        onCdp(JSON.parse(text));
      }
    });
    const { targetInfos } = await cdp('Target.getTargets');
    const { targetId } = targetInfos.find((t) => t.type === 'page') ?? await cdp('Target.createTarget', { url: 'about:blank' });
    ({ sessionId: page } = await cdp('Target.attachToTarget', { targetId, flatten: true }));
    await cdp('Page.enable');
    await cdp('Runtime.enable');
    await cdp('Debugger.enable');
    await cdp('Debugger.setBlackboxPatterns', { patterns: [INSTALLED.source] });
    // Un script compilé attend, avant de tourner, que les points d'arrêt de ses sources soient posés.
    await cdp('Debugger.setInstrumentationBreakpoint', { instrumentation: 'beforeScriptWithSourceMapExecution' });
    respond(request);
    emit('initialized');
  } catch (error) {
    respond(request, {}, String(error.message ?? error));
    stopAll();
  }
}

function spawnServer(program, args, cwd, env = {}) {
  return spawn(program, args, {
    cwd,
    // Son propre groupe, pour l'arrêter avec tout ce qu'il a lancé.
    detached: process.platform !== 'win32',
    windowsHide: true,
    // Entrée laissée ouverte : Vite s'arrête quand elle se ferme.
    stdio: ['pipe', 'pipe', 'pipe'],
    env: { ...process.env, PATH: dirname(process.execPath) + delimiter + process.env.PATH, NO_COLOR: '1', BROWSER: 'none', ...env },
  });
}

/// Lance la tâche qu'une configuration demande d'abord. `ended` se résout quand elle finit bien ; `onText` reçoit ce qu'elle dit.
function startTask({ label, program, args, cwd }, onText = () => {}) {
  server = spawnServer(program, args, cwd);
  for (const category of ['stdout', 'stderr']) {
    server[category].on('data', (data) => {
      output(data.toString(), category);
      onText(data.toString().replace(/\x1b\[[0-9;]*m/g, ''));
    });
  }
  return new Promise((resolve, reject) => {
    server.on('error', reject);
    server.on('close', (code) => {
      server = null;
      if (code === 0) resolve();
      else reject(new Error(`la tâche « ${label} » s'est arrêtée avec le code ${code}`));
    });
  });
}

/// Une tâche de fond est prête quand elle l'écrit ; les autres, quand elles ont fini.
async function runBefore(task) {
  if (!task.background) return startTask(task);
  if (!task.ready) throw new Error(`rien ne dit quand la tâche de fond « ${task.label} » est prête (il lui faut un « endsPattern »)`);
  const pattern = new RegExp(task.ready);
  let said = '';
  let announce;
  const ready = new Promise((resolve) => { announce = resolve; });
  await Promise.race([ready, startTask(task, (text) => { if (pattern.test(said += text)) announce(); })]);
}

function answers(url) {
  const { hostname, port, protocol } = new URL(url);
  return new Promise((resolve) => {
    const probe = connect({ host: hostname.replace(/^\[|\]$/g, ''), port: port || (protocol === 'https:' ? 443 : 80) });
    const end = (found) => { probe.destroy(); resolve(found); };
    probe.once('connect', () => end(true));
    probe.once('error', () => end(false));
    probe.setTimeout(2000, () => end(false));
  });
}

/// L'adresse locale qu'un serveur dit servir, dans ce qu'il a écrit.
function announced(said) {
  return /(?:(?:local|running|listening|started|ready|open).*?|^\s*)(https?:\/\/(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):\d+[^\s'"]*)(?=\s)/im.exec(said)?.[1].replace(/0\.0\.0\.0|\[::\]/, 'localhost');
}

/// Attend que quelque chose réponde à `url`, une fois lancée la tâche qui la sert.
async function openSite(url, task) {
  if (await answers(url)) {
    if (task) output(`Un serveur répond déjà à ${url} : Kiln s'en sert, sans lancer « ${task.label} ».\n`);
    return url;
  }
  if (!task) throw new Error(`rien ne répond à ${url} : lancez d'abord le serveur, ou donnez une « preLaunchTask » à cette configuration`);
  let failure;
  let ended = false;
  let said = '';
  let other = 0; // depuis quand une autre adresse est annoncée
  startTask(task, (text) => { said += text; }).then(() => { ended = true; }, (error) => { failure = error; });
  for (const start = Date.now(); Date.now() - start < 120000;) {
    // Avant de demander si l'on répond : une tâche finie ne servira plus rien.
    const over = ended;
    if (failure) throw failure;
    if (await answers(url)) return url;
    // Le port du script a changé sans que `launch.json` suive : la page est là où le serveur le dit.
    const found = announced(said);
    if (found && new URL(found).port !== new URL(url).port) {
      other ||= Date.now();
      if (Date.now() - other > 1000 && await answers(found)) {
        const { origin } = new URL(found);
        const { pathname, search, hash } = new URL(url);
        output(`\n« ${task.label} » sert ${origin}, et non ${new URL(url).origin} : Kiln ouvre la première adresse. Corrigez l'« url » de launch.json.\n`);
        return origin + pathname + search + hash;
      }
    }
    if (over) throw new Error(`la tâche « ${task.label} » est finie, et rien ne répond à ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error(`rien ne répond à ${url} au bout de deux minutes`);
}

/// Lance `npm run <script>` et attend l'adresse qu'il annonce.
function startServer(script) {
  return new Promise((resolve, reject) => {
    const windows = process.platform === 'win32';
    // npm est un script `.cmd` sous Windows, qui demande un interpréteur ; `script` est l'un des noms que Kiln cherche.
    server = spawnServer(...(windows ? ['cmd', ['/D', '/C', `npm run --silent ${script}`]] : ['npm', ['run', '--silent', script]]), directory);
    let said = '';
    const slow = setTimeout(() => reject(new Error(`« npm run ${script} » n'a annoncé aucune adresse en deux minutes`)), 120000);
    const listen = (category) => (data) => {
      const text = data.toString();
      output(text, category);
      if (address) return;
      said += text.replace(/\x1b\[[0-9;]*m/g, '');
      // Angular et `react-scripts` nomment le port déjà pris, Vite l'adresse de celui qui tourne pour ce projet.
      const port = /port (\d+) is already in use|already running on port (\d+)/i.exec(said)?.slice(1).find(Boolean);
      const busy = port ? `http://localhost:${port}/` : /another \w+ dev process for this project at (https?:\/\/\S+)/i.exec(said)?.[1];
      const found = busy ?? announced(said);
      if (!found) return;
      if (busy) output(`\nUn serveur tourne déjà à l'adresse ${busy} : Kiln s'en sert.\n`);
      clearTimeout(slow);
      address = found;
      resolve(address);
    };
    server.stdout.on('data', listen('stdout'));
    server.stderr.on('data', listen('stderr'));
    server.on('error', reject);
    server.on('close', (code) => {
      server = null;
      clearTimeout(slow);
      reject(new Error(`« npm run ${script} » s'est arrêté avec le code ${code}`));
    });
  });
}
function stopAll() {
  if (child && !child.killed) child.kill();
  if (browser && !browser.killed) browser.kill();
  if (server) {
    const { pid } = server;
    server = null;
    if (process.platform === 'win32') spawnSync('taskkill', ['/pid', String(pid), '/T', '/F'], { windowsHide: true });
    else try { process.kill(-pid, 'SIGTERM'); } catch { /* déjà fini */ }
  }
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
    if (inBrowser) return void loading.set(params.scriptId, readPageMap(params));
    // Pas trouvé en fouillant le projet (un paquet voisin, du code compilé en mémoire) : ce qu'il exécute en se chargeant a pu
    // tourner avant que ses points d'arrêt soient posés.
    const map = maps.has(params.url) ? undefined : readMap(params);
    if (map) {
      maps.set(params.url, map);
      const placed = [...breakpoints.values()].map((wanted) => place(params.url, map, wanted).catch(() => {}));
      loading.set(params.scriptId, Promise.all(placed));
    }
  } else if (method === 'Debugger.paused') {
    if (inTest && inBrowser && !configured) held = params;
    else paused(params);
  }
  else if (method === 'Debugger.resumed') {
    frames = [];
    emit('continued', { threadId: 1, allThreadsContinued: true });
  }
  else if (method === 'Target.targetCreated' || method === 'Target.targetInfoChanged') {
    if (params.targetInfo.type === 'page' && /^https?:/.test(params.targetInfo.url)) onPage?.(params.targetInfo);
  }
  else if (!inBrowser || (inTest && method !== 'Runtime.executionContextsCleared')) return; // La console de Node, comme celle d'un test, passe déjà par la sortie standard du programme.
  else if (method === 'Runtime.consoleAPICalled') output(`${params.args.map((a) => (a.type === 'string' ? a.value : show(a))).join(' ')}\n`);
  else if (method === 'Runtime.exceptionThrown') output(`${params.exceptionDetails.exception?.description ?? params.exceptionDetails.text}\n`, 'stderr');
  else if (method === 'Runtime.executionContextsCleared') {
    // La page se recharge : ses scripts, et les points d'arrêt posés dedans, n'existent plus.
    for (const known of [scripts, maps, loading]) known.clear();
    for (const wanted of breakpoints.values()) wanted.ids.length = 0;
  } else if (method === 'Target.detachedFromTarget' && params.sessionId === page) finish(0);
}

const BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

// Ce qui n'est pas du projet : paquets installés, et caches où Vite et Angular les regroupent. Dans une adresse de
// Webpack, le fichier suit les outils qui l'ont transformé, séparés par des `!`.
const INSTALLED = /\/__vitest\w*__\/|[\\/]node_modules[\\/][^!]*$|\/\.vite\/|\/\.angular\/|\/@vite\//;

/// La carte de source d'un script : ses fichiers, en chemins du disque. Celles des paquets installés sont ignorées : leurs
/// sources ne sont en général pas livrées.
function readMap({ url: named, sourceMapURL }) {
  // Jest nomme ses scripts par leur chemin.
  const url = isAbsolute(named) ? pathToFileURL(named).href : named;
  if (!sourceMapURL || !url.startsWith('file:') || INSTALLED.test(url)) return undefined;
  try {
    const inline = inlineMap(sourceMapURL);
    const at = fileURLToPath(inline ? url : new URL(sourceMapURL, url));
    return parseMap(inline ?? fs.readFileSync(at, 'utf8'), (source, root) => join(dirname(at), root.startsWith('file:') ? fileURLToPath(root) : root, source));
  } catch { return undefined; }
}
/// La même, dans Chrome, où le serveur la donne ; pose les points d'arrêt qu'elle permet.
async function readPageMap({ scriptId, url, sourceMapURL }) {
  // Webpack range souvent chaque fichier dans un `eval`, à une adresse `webpack-internal:` : sa carte est alors dedans.
  if (!sourceMapURL || INSTALLED.test(url) || !(/^https?:/.test(url) || sourceMapURL.startsWith('data:'))) return;
  try {
    const at = new URL(sourceMapURL, url);
    const text = inlineMap(sourceMapURL) ?? await (await fetch(at)).text();
    const base = at.protocol === 'data:' ? url : at;
    const map = parseMap(text, (source, root) => (isAbsolute(source) && source.startsWith(directory) ? source : pathOf(new URL(root + source, base).href)));
    if (!map || !scripts.has(scriptId)) return;
    maps.set(scriptId, map);
    for (const wanted of breakpoints.values()) await place(scriptId, map, wanted);
  } catch { /* sans carte, on montre le script tel quel */ }
}
function inlineMap(sourceMapURL) {
  if (!sourceMapURL.startsWith('data:')) return undefined;
  const comma = sourceMapURL.indexOf(',');
  const data = sourceMapURL.slice(comma + 1);
  return sourceMapURL.slice(0, comma).endsWith(';base64') ? Buffer.from(data, 'base64').toString() : decodeURIComponent(data);
}
function parseMap(text, locate) {
  const map = JSON.parse(text);
  if (typeof map.mappings !== 'string') return undefined;
  const files = map.sources.map((source, index) => {
    if (!source) return undefined;
    if (source.startsWith('file:')) return fileURLToPath(source);
    // Webpack nomme ses sources `webpack://projet/./src/main.ts`, depuis le dossier du projet.
    const packed = /^webpack:\/\/[^/]*\/(.*)$/.exec(source);
    if (!packed) return locate(source, map.sourceRoot ?? '');
    const file = isAbsolute(packed[1]) ? packed[1] : join(directory, packed[1].replace(/\?.*$/, ''));
    // Plusieurs étapes d'un même fichier portent son nom, suivi d'une empreinte : seule celle qui a son texte est la source.
    const content = map.sourcesContent?.[index];
    if (typeof content !== 'string' || !/\?[0-9a-f]+$/.test(packed[1])) return file;
    const lines = (text) => text.replaceAll('\r\n', '\n');
    try { return lines(fs.readFileSync(file, 'utf8')) === lines(content) ? file : undefined; } catch { return undefined; }
  });
  return { files, keys: files.map((file) => file && key(file)), mappings: map.mappings, lines: null };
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
  const map = maps.get(inBrowser ? scriptId : url);
  if (map) {
    const segments = linesOf(map)[lineNumber] ?? [];
    const found = segments.findLast((s) => s[0] <= columnNumber) ?? segments[0];
    if (found?.length > 1 && map.files[found[1]]) return { path: map.files[found[1]], line: found[2] + 1, column: found[3] + 1 };
  }
  return { path: pathOf(url), line: lineNumber + 1, column: columnNumber + 1, added: Boolean(map) };
}

/// Pose les points d'arrêt d'un fichier dans un script compilé ; rend les lignes où ils tombent, la suivante qui a du code.
async function place(script, map, wanted) {
  const file = map.keys.indexOf(key(wanted.path));
  if (file < 0) return;
  const url = inBrowser ? scripts.get(script) : script;
  // Un script compilé en mémoire porte l'adresse de sa source, mais pas ses lignes.
  if (key(pathOf(url) ?? '') === key(wanted.path)) await forget(wanted.byUrl.splice(0));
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
      const where = { lineNumber: best.row, columnNumber: best.column };
      const condition = wish.condition ? { condition: wish.condition } : {};
      const { breakpointId } = inBrowser
        ? await cdp('Debugger.setBreakpoint', { location: { scriptId: script, ...where }, ...condition })
        : await cdp('Debugger.setBreakpointByUrl', { ...where, urlRegex: `^${escapeRegex(url)}$`, ...condition });
      wanted.ids.push(breakpointId);
      spots.set(breakpointId, { path: map.files[file], line: wish.at });
    } catch { /* déjà posé au même endroit */ }
  }
  // Une demande plus récente a pu remplacer celle-ci pendant la pose.
  if (breakpoints.get(key(wanted.path)) !== wanted) await forget(wanted.ids.splice(0));
}
async function forget(ids) {
  for (const id of ids) gone.add(id);
  for (const breakpointId of ids) await cdp('Debugger.removeBreakpoint', { breakpointId }).catch(() => {});
}

function noTimeout({ callFrames: [{ callFrameId }] }) {
  return cdp('Debugger.evaluateOnCallFrame', { callFrameId, expression: NO_TIMEOUT }).catch(() => {});
}
async function paused(params) {
  if (params.reason === 'instrumentation') {
    // Chrome n'évalue rien pendant cet arrêt-là.
    if (inTest && !inBrowser) await noTimeout(params);
    await loading.get(params.data?.scriptId ?? params.callFrames[0]?.location.scriptId);
    return void cdp('Debugger.resume').catch(() => {});
  }
  const hits = params.hitBreakpoints ?? [];
  let byBreakpoint = hits.some((id) => !gone.has(id));
  if (hits.length && !byBreakpoint && !step) {
    // Posé d'après les lignes de la source, avant que la carte du script donne les siennes : c'est rarement le bon endroit.
    const { location } = params.callFrames[0];
    await loading.get(location.scriptId);
    const { path, line, added } = placeOf(location);
    const wishes = breakpoints.get(key(path ?? ''))?.wishes ?? [];
    byBreakpoint = !added && wishes.some((wish) => (wish.at ?? wish.line) === line && !wish.condition);
    if (!byBreakpoint) return void cdp('Debugger.resume').catch(() => {});
  }
  // Le premier arrêt est celui de `--inspect-brk` : on le saute, sauf si une ligne s'y trouve.
  if (!started && !byBreakpoint && params.reason !== 'exception') {
    started = true;
    if (inTest) await noTimeout(params);
    return void cdp('Debugger.resume').catch(() => {});
  }
  started = true;
  // Un pas qui tombe dans ce que le compilateur a ajouté continue jusqu'au code du projet.
  if (step && !byBreakpoint && skipped < 50 && placeOf(params.callFrames[0].location).added) {
    skipped++;
    return void cdp(step === 'Debugger.stepInto' ? 'Debugger.stepOut' : step).catch(() => {});
  }
  // Vitest donne ce qu'un test importe par un accesseur à lui : « Entrer » en ressort, puis entre dans l'appel qui suit.
  if (entering && !byBreakpoint && skipped < 50) {
    const top = params.callFrames[0].location;
    const outside = INSTALLED.test(scripts.get(top.scriptId) ?? '');
    if (outside || (skipped && lineOf(top) === entering)) {
      skipped++;
      return void cdp(outside ? 'Debugger.stepOut' : 'Debugger.stepInto').catch(() => {});
    }
  }
  frames = params.callFrames;
  // V8 s'arrête à la fin d'un `return` : dans du code compact, c'est déjà la ligne suivante.
  spot = spots.get(hits.find((id) => !gone.has(id) && spots.has(id)));
  references.clear();
  locals.clear();
  const reason = byBreakpoint ? 'breakpoint' : params.reason === 'exception' ? 'exception' : 'step';
  emit('stopped', { reason, threadId: 1, allThreadsStopped: true });
}
function lineOf(location) {
  const { path, line } = placeOf(location);
  return `${path}:${line}`;
}
function resume(method) {
  step = method === 'Debugger.resume' ? null : method;
  entering = inTest && method === 'Debugger.stepInto' && frames.length ? lineOf(frames[0].location) : null;
  skipped = 0;
  cdp(method).catch(() => {});
}

/// Le fichier du disque que montre une url.
function pathOf(url) {
  try {
    if (url.startsWith('file:')) return fileURLToPath(url);
    if (!inBrowser && isAbsolute(url)) return url;
    if (!inBrowser || new URL(url).origin !== new URL(address).origin) return undefined;
    const path = decodeURIComponent(new URL(url).pathname);
    // Vite donne ainsi les fichiers hors de son dossier.
    if (path.startsWith('/@fs/')) return join(path.slice(process.platform === 'win32' ? 5 : 4));
    // L'application peut être servie sous un préfixe (`/admin/src/main.ts`).
    const parts = path.split('/').filter(Boolean);
    for (; parts.length; parts.shift()) {
      const file = join(directory, ...parts);
      if (fs.existsSync(file)) return file;
    }
  } catch { /* pas un fichier */ }
  return undefined;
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
        urlRegex: inBrowser
          ? `^https?://.*/${escapeRegex(encodeURI(relative(directory, path).replaceAll('\\', '/')))}(\\?[tv]=[^&]*)?$` // pas `App.vue?type=style` : Vite sert aussi le style à cette adresse
          : `(${escapeRegex(pathToFileURL(path).href)}|^${escapeRegex(path)})$`,
        ...(wish.condition ? { condition: wish.condition } : {}),
      });
      wanted.byUrl.push(set.breakpointId);
      wish.set = true;
    } catch { wish.set = false; }
  }
  if (!inBrowser && !inTest && !/\.[cm]?js$/.test(path)) searchProject();
  for (const [script, map] of [...maps]) await place(script, map, wanted);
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
      case 'launch': return await (args.browser ? launchBrowser : args.test ? launchTest : launch)(request);
      case 'setBreakpoints': return await setBreakpoints(request);
      case 'setExceptionBreakpoints': return respond(request);
      case 'configurationDone':
        configured = true;
        respond(request);
        if (inTest && inBrowser) return void (held && paused(held));
        return void cdp(...(inBrowser ? ['Page.navigate', { url: address }] : ['Runtime.runIfWaitingForDebugger'])).catch(() => {});
      case 'threads': return respond(request, { threads: [{ id: 1, name: 'main' }] });
      case 'stackTrace': {
        // Les fonctions internes de Node (`node:…`) ne disent rien du programme : on ne les montre pas.
        const list = frames
          .map((frame, id) => ({ frame, id, url: scripts.get(frame.location.scriptId) ?? '' }))
          .filter(({ url }) => !url.startsWith('node:'))
          .slice(0, args.levels ?? 50)
          .map(({ frame, id }) => {
            const { path, line, column } = id === 0 && spot ? { ...spot, column: 1 } : placeOf(frame.location);
            return {
              id, name: frame.functionName || '(anonyme)', line, column,
              ...(path ? { source: { path, name: basename(path) } } : {}),
            };
          });
        return respond(request, { stackFrames: list, totalFrames: list.length });
      }
      case 'scopes': {
        const frame = frames[args.frameId];
        const chain = (frame?.scopeChain ?? []).filter((s) => s.type !== 'global');
        if (!chain.length) return respond(request, { scopes: [] });
        // Une fonction a une portée par bloc, et parfois une pour ses paramètres : on les montre ensemble.
        const last = chain.findLastIndex((s) => s.type === 'local');
        const own = last < 0 ? Math.max(1, chain.findIndex((s) => s.type !== 'block')) : last + 1;
        const outer = chain.slice(own).map((scope) => ({ name: scopeName(scope.type), variablesReference: reference(scope.object), expensive: false }));
        const id = nextReference++;
        locals.set(id, { objects: chain.slice(0, own).map((s) => s.object.objectId), receiver: frame.this, outer });
        return respond(request, { scopes: [{ name: scopeName('local'), variablesReference: id, expensive: false }, ...outer] });
      }
      case 'variables': {
        const local = locals.get(args.variablesReference);
        const objects = local?.objects ?? [references.get(args.variablesReference)].filter(Boolean);
        const seen = new Map();
        if (local?.receiver && local.receiver.type !== 'undefined') seen.set('this', { value: local.receiver });
        for (const objectId of objects) {
          const { result } = await cdp('Runtime.getProperties', { objectId, ownProperties: true, accessorPropertiesOnly: false });
          // Le bloc le plus proche cache les variables du même nom plus loin.
          for (const p of result) if ((p.value || p.get) && !seen.has(p.name)) seen.set(p.name, p);
        }
        const variables = [...seen].map(([name, p]) => ({ name, value: p.value ? show(p.value) : '(accesseur)', variablesReference: reference(p.value) }));
        // Ce que la fonction voit autour d'elle se déplie à la demande.
        for (const { name, variablesReference } of local?.outer ?? []) variables.push({ name: `(${name.toLowerCase()})`, value: '', variablesReference });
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
        stopAll();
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
process.stdin.on('end', () => process.exit(0));
process.on('SIGTERM', () => process.exit(0));
process.on('exit', stopAll);
