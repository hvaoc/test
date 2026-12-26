// Tally starts without a connection: the page, the program and what it
// fetched are kept here. scripts/build-web.sh fills in the first two lines.
const BUILD = "dev";
const FILES = [];
const NAME = `tally-${BUILD}`;

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    const kept = await caches.open(NAME);
    await kept.addAll(["./", ...FILES]);
    await self.skipWaiting();
  })());
});

self.addEventListener("activate", (event) => {
  event.waitUntil((async () => {
    const old = (await caches.keys()).filter((name) => name.startsWith("tally-") && name !== NAME);
    await Promise.all(old.map((name) => caches.delete(name)));
    await self.clients.claim();
  })());
});

// What the page fetched before this was there to see it.
self.addEventListener("message", (event) => {
  event.waitUntil((async () => {
    const kept = await caches.open(NAME);
    for (const url of event.data) {
      if (new URL(url).origin === location.origin && !(await kept.match(url))) await kept.add(url).catch(() => {});
    }
  })());
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  // The server Tally syncs with is none of its business.
  if (request.method !== "GET" || url.origin !== location.origin) return;
  event.respondWith((async () => {
    const kept = await caches.open(NAME);
    // The page is asked for anew, for a newer Tally to be found. A link
    // from an email has a code in its address, which is not kept.
    if (request.mode === "navigate") {
      try {
        return await fetch(request);
      } catch {
        return (await kept.match("./")) ?? Response.error();
      }
    }
    // Everything else belongs to this build and does not change.
    const found = await kept.match(request);
    if (found) return found;
    const answer = await fetch(request);
    if (answer.ok) await kept.put(request, answer.clone());
    return answer;
  })());
});
