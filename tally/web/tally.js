// What Tally needs of the browser: its databases kept in IndexedDB, calls
// to the server, and the live line. src/web.rs is the other half.

const NAME = "tally";
const PIECE = 65536;

const asked = (request) => new Promise((yes, no) => {
  request.onsuccess = () => yes(request.result);
  request.onerror = () => no(request.error);
});

let base;
function open() {
  return (base ??= (() => {
    const request = indexedDB.open(NAME, 1);
    // A database is its size, and its bytes in pieces by [name, number].
    request.onupgradeneeded = () => {
      request.result.createObjectStore("sizes");
      request.result.createObjectStore("pieces");
    };
    return asked(request);
  })());
}

/// Every database there is: [[name, bytes], ...].
export async function load() {
  const db = await open();
  const doing = db.transaction(["sizes", "pieces"]);
  const [sizes, pieces] = [doing.objectStore("sizes"), doing.objectStore("pieces")];
  const [names, lengths] = await Promise.all([asked(sizes.getAllKeys()), asked(sizes.getAll())]);
  return Promise.all(names.map(async (name, n) => {
    const all = await asked(pieces.getAll(IDBKeyRange.bound([name, 0], [name, Infinity])));
    const bytes = new Uint8Array(lengths[n]);
    all.forEach((piece, at) => bytes.set(piece, at * PIECE));
    return [name, bytes];
  }));
}

/// The pieces of `name` that changed, all of them or none.
export async function save(name, size, numbers, pieces) {
  const db = await open();
  const doing = db.transaction(["sizes", "pieces"], "readwrite");
  const kept = new Promise((yes, no) => {
    doing.oncomplete = () => yes();
    doing.onabort = doing.onerror = () => no(doing.error);
  });
  doing.objectStore("sizes").put(size, name);
  const store = doing.objectStore("pieces");
  numbers.forEach((number, n) => store.put(pieces[n], [name, number]));
  store.delete(IDBKeyRange.bound([name, Math.ceil(size / PIECE)], [name, Infinity]));
  await kept;
}

/// Called when the page may be about to go, and when another tab wants the
/// to-dos: `then` is called once they are kept.
export function leaving(keep) {
  addEventListener("pagehide", () => keep(() => {}));
  document.addEventListener("visibilitychange", () => document.hidden && keep(() => {}));
  globalThis.tallyKeep = () => new Promise((then) => keep(then));
}

export const pause = (ms) => new Promise((then) => setTimeout(then, ms));

export async function call(url, token, body) {
  const headers = {};
  if (token) headers.Authorization = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  // No redirects: a token is for the server it was given for.
  const answer = await fetch(url, { method: body === undefined ? "GET" : "POST", headers, body, redirect: "error", credentials: "omit", signal: AbortSignal.timeout(60000) });
  return [answer.status, await answer.text()];
}

/// The live line; `heard("open" | "said" | "lost", text)`.
export function line(url, heard) {
  const socket = new WebSocket(url);
  socket.onopen = () => heard("open", "");
  socket.onmessage = (event) => typeof event.data === "string" && heard("said", event.data);
  socket.onclose = () => heard("lost", "");
  return socket;
}

export const say = (socket, text) => socket.readyState === WebSocket.OPEN && socket.send(text);
export function hang_up(socket) {
  socket.onopen = socket.onmessage = socket.onclose = null;
  socket.close();
}

export const ready = () => document.documentElement.setAttribute("data-tally-ready", "1");

export const address = () => location.href;
export const plain_address = () => history.replaceState(null, "", location.pathname);

/// `then` is called when icons that were asked for have come.
export function icons_came(then) {
  new PerformanceObserver((got) => {
    // The answer is read just after it is noted here.
    if (got.getEntries().some((entry) => entry.name.includes("/assets/"))) setTimeout(then, 50);
  }).observe({ type: "resource", buffered: true });
}
