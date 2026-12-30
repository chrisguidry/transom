// transom's service worker. It shows a notification for each exchange
// that arrives and each answer to one this person sent, clears it when the exchange ends anywhere, is read on any
// device, or is deleted, marks the exchange read when the person dismisses
// it, and sends the reply when a notification's button is a choice. When
// the browser's session ends, it clears them all and says so. An ongoing
// exchange's notification that still shows is redrawn, without a sound,
// with each revision and with its end.

// A new worker takes over as soon as it installs, rather than once every
// page has closed, so the push handlers change with a deploy. It keeps no
// caches and answers no fetches, so an open page loses nothing when it
// does. Claiming the pages lets a click on a notification find a page
// that opened before the worker first installed.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  const push = event.data ? event.data.json() : null;
  if (push && push.event === "received") {
    event.waitUntil(arrive(push));
  } else if (push && push.event === "replied") {
    event.waitUntil(show(push));
  } else if (push && push.event === "ended" && push.revision) {
    event.waitUntil(end(push));
  } else if (push && ["ended", "read", "gone"].includes(push.event)) {
    // A read of many exchanges at once names them all in `ids`.
    event.waitUntil(clear(push.ids || [push.id]));
  } else if (push && push.event === "signed-out") {
    event.waitUntil(signedOut());
  }
});

// The server sends this push once, as it forgets this browser's device,
// so the notifications it shows can no longer be answered or cleared:
// they close, the subscription ends, and one notification says why.
//
// A push service keeps the push for a day for a browser that is offline,
// and by the time it arrives the person may have signed in again and
// subscribed with the same endpoint, which unsubscribing would end. So
// the worker first asks the server whether this browser is signed in:
// home answers a session with a redirect and anything else with 401. A
// browser that is signed in again shows nothing. Chrome expects every
// push to show a notification and may show one of its own, that the site
// updated in the background, which is wrong only in being vague; telling
// a person who is signed in that they were signed out would be wrong, and
// would send them to sign in for nothing. A server that cannot be reached
// is taken at its word that the session ended.
async function signedOut() {
  if (await signedIn()) return;
  for (const notification of await self.registration.getNotifications()) {
    notification.close();
  }
  const subscription = await self.registration.pushManager.getSubscription();
  await subscription?.unsubscribe();
  return self.registration.showNotification("You were signed out of transom", {
    body: "Sign in again to get notifications.",
    tag: "signed-out",
    data: { event: "signed-out" },
  });
}

async function signedIn() {
  try {
    const response = await fetch("/", {
      headers: { accept: "application/json" },
      redirect: "manual",
    });
    return response.type === "opaqueredirect";
  } catch {
    return false;
  }
}

// The server pushes an arrival only for a revision that sounds: a start,
// an update that raised the urgency, or an urgent repeat. A push service
// may deliver one late, after the exchange changed or ended, and a late
// push changes nothing: not a notification that shows a later revision or
// the end, and, for an urgent push, which may be a repeat that the end
// came after, not one the person dismissed once the exchange is no longer
// open. A server that cannot be reached is taken to still have it open.
async function arrive(push) {
  const shown = await showing(push.id);
  if (shown && (shown.data.ended || shown.data.revision > (push.revision ?? 0))) return;
  if (!shown && push.urgency === "urgent" && !(await stillOpen(push.id))) return;
  return show(push);
}

async function stillOpen(id) {
  try {
    const response = await fetch(`/exchanges/${id}`, { headers: { accept: "application/json" } });
    return !response.ok || (await response.json()).state === "open";
  } catch {
    return true;
  }
}

// The urgency decides how a notification shows: urgent and high stay up
// until the person acts on them, and low makes no sound. The server sends
// no push for very-low, which only the inbox shows. A notification that
// takes the place of one with the same tag, as a repeat or a message with
// the same key does, alerts again unless it is silent, and a quiet redraw
// is silent.
async function show(push, quiet = false) {
  const silent = quiet || push.urgency === "low";
  return self.registration.showNotification(push.title, {
    body: push.body,
    icon: await picture(push.icon, BADGES[push.disposition]),
    tag: push.tag || push.id,
    data: push,
    requireInteraction: !push.ended && (push.urgency === "urgent" || push.urgency === "high"),
    silent,
    renotify: !silent,
    actions: push.choices.map((choice, index) => ({ action: String(index), title: choice.label })),
  });
}

// The notification of exchange `id`'s arrival that still shows, if any.
// Its tag can be a key that several exchanges share, so it is found by its
// data. One of an answer is not redrawn: it says what someone answered,
// whatever the exchange says since.
async function showing(id) {
  const shown = await self.registration.getNotifications();
  return shown.find(({ data }) => data?.event === "received" && data.id === id);
}

// An open page hears every revision on its live feed and passes on each
// one of an ongoing exchange, which redraws its notification if that
// still shows and is older. A dismissed one stays dismissed.
self.addEventListener("message", (event) => {
  const view = event.data?.redraw;
  if (view) event.waitUntil(redraw(view));
});

async function redraw(view) {
  const shown = await showing(view.id);
  if (!shown || view.revision <= (shown.data.revision ?? 0)) return;
  return show(drawn(shown.data, view), true);
}

// An ongoing exchange's end is quiet: the notification that still shows
// says how it ended, with no buttons, and one that does not show stays
// gone. The push names only the exchange, so the worker reads the rest
// with the session's cookie, and closes the notification if it cannot.
async function end(push) {
  const shown = await showing(push.id);
  if (!shown) return;
  try {
    const response = await fetch(`/exchanges/${push.id}`, { headers: { accept: "application/json" } });
    const view = response.ok ? await response.json() : null;
    if (view?.state === "ended") return show(drawn(shown.data, view), true);
  } catch {
    // Closing below is all that is left to do.
  }
  shown.close();
}

// What the notification `data` showed, redrawn from `view`, a revision of
// its exchange, as the server draws an arrival.
function drawn(data, view) {
  const message = view.message;
  const ended = view.state === "ended";
  const body = message.body ?? "";
  const title = message.summary || body.split("\n")[0] || "A new message";
  const offered = ended || !view.replyable ? [] : message.choices ?? [];
  return {
    ...data,
    title: clip(title, 120),
    body: ended ? ending(view) : clip(`${view.from_name ?? view.from}: ${body}`, 300),
    icon: view.from_picture ?? data.icon,
    choices: offered.slice(0, 2).map((choice) => ({ label: clip(choice.label, 40), key: choice.id ?? choice.label })),
    urgency: message.urgency,
    disposition: message.disposition,
    revision: view.revision,
    alerted: view.alerted,
    ended,
  };
}

function clip(text, most) {
  return [...text].length <= most ? text : `${[...text].slice(0, most - 1).join("")}…`;
}

// The words of an end, as the inbox says them, by the rules in
// server/src/web/ongoing.rs: one the server marked resolved, which it does
// to a problem at every end but its lease's, resolved; a problem whose
// lease ran out has no end reported; and one with a known end ended early
// or after how long it lasted.
function ending(view) {
  const ended = new Date(view.ended);
  const lasted = lasting((ended - new Date(view.started)) / 1000);
  const early = view.until ? (new Date(view.until) - ended) / 1000 : 0;
  const disposition = view.message.disposition;
  if (disposition === "resolved") return `Resolved after ${lasted}`;
  const lapsed = disposition === "problem" && view.ended_by === "deadline";
  if (lapsed && !view.until) return `No end reported in ${lasted}`;
  if (early >= 60) return `Ended ${lasting(early)} early`;
  return `Ended after ${lasted}`;
}

function lasting(seconds) {
  if (seconds < 3600) return `${Math.max(1, Math.floor(seconds / 60))}m`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h`;
  return `${Math.floor(seconds / 86400)}d`;
}

// The badge of each disposition that has one, as the page draws it on the
// sender's picture: its color, from the stylesheet's light palette, since
// a worker reads no stylesheet, and its glyph, a stroke in a box of 12
// units.
const BADGES = {
  problem: { color: "#c2412d", glyph: "M6 2.9v3.9M6 9.1h.01" },
  resolved: { color: "#2f7d4f", glyph: "M3.2 6.3l1.9 1.9 3.7-4.1" },
  question: {
    color: "#3d5a73",
    glyph: "M4.3 4.7a1.75 1.75 0 1 1 2.6 1.5c-.6.35-.9.7-.9 1.2M6 9.5h.01",
  },
};

// The sender's picture, as a data: URL, with `badge` on its upper right
// when the message's disposition has one. Only those signed in may see a
// picture, and browsers differ on whether they fetch a notification's
// icon with the session's cookie, so the worker fetches it with the
// cookie itself. A picture that does not load leaves the notification
// without an icon rather than without a notification, and a browser that
// cannot draw in a worker shows the picture without its badge.
async function picture(url, badge) {
  if (!url) {
    return undefined;
  }
  try {
    const response = await fetch(url);
    if (!response.ok) {
      return undefined;
    }
    const plain = await response.blob();
    return dataUrl(badge ? await badged(plain, badge).catch(() => plain) : plain);
  } catch {
    return undefined;
  }
}

// `picture` at 192 pixels with `badge` on its upper right, in the page's
// proportions: 18 of the picture's 40 pixels across, with a ring of 2,
// which is white here, where no page gives a paper color.
async function badged(picture, badge) {
  const size = 192;
  const across = (size * 18) / 40;
  const ring = (across * 2) / 18;
  const canvas = new OffscreenCanvas(size, size);
  const context = canvas.getContext("2d");
  context.drawImage(await createImageBitmap(picture), 0, 0, size, size);
  context.translate(size - across, 0);
  context.beginPath();
  context.arc(across / 2, across / 2, across / 2, 0, 2 * Math.PI);
  context.fillStyle = "#ffffff";
  context.fill();
  context.beginPath();
  context.arc(across / 2, across / 2, across / 2 - ring, 0, 2 * Math.PI);
  context.fillStyle = badge.color;
  context.fill();
  // The glyph's box of 12 units is the badge inside its ring.
  const unit = (across - 2 * ring) / 12;
  context.translate(ring, ring);
  context.scale(unit, unit);
  context.strokeStyle = "#ffffff";
  context.lineWidth = 1.6;
  context.lineCap = "round";
  context.lineJoin = "round";
  context.stroke(new Path2D(badge.glyph));
  return canvas.convertToBlob({ type: "image/png" });
}

async function dataUrl(blob) {
  // A picture is at most 256 KiB, more than one call to fromCharCode
  // takes as arguments, so it is turned into a string in pieces.
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = "";
  for (let at = 0; at < bytes.length; at += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return `data:${blob.type};base64,${btoa(binary)}`;
}

// A notification's tag can be a key that several exchanges share, so the
// exchange it shows is found by its data instead.
async function clear(ids) {
  for (const notification of await self.registration.getNotifications()) {
    if (notification.data && ids.includes(notification.data.id)) {
      notification.close();
    }
  }
}

// Dismissing a notification reads its exchange, as swiping one away does
// on the phone. Closing one from here, as a click or a clear does, fires
// no close event, so only the person's dismissal reads it.
self.addEventListener("notificationclose", (event) => {
  const push = event.notification.data;
  if (!["received", "replied"].includes(push?.event)) return;
  event.waitUntil(
    fetch(`/exchanges/${push.id}/@${push.reader}`, {
      method: "PUT",
      headers: { "hx-request": "true" },
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const push = event.notification.data;
  if (push?.event === "signed-out") {
    event.waitUntil(self.clients.openWindow("/login"));
    return;
  }
  const choice = event.action ? push.choices[Number(event.action)] : null;
  event.waitUntil(choice ? answer(push, choice) : open(push));
});

// A choice is sent as the page sends it, with the session's cookie, and
// with the revision the notification drew, so a button never answers a
// revision the person did not see. If it is refused, as when the session
// has ended or the exchange changed since, the exchange opens instead,
// and a session that has ended sends that page to sign in.
async function answer(push, choice) {
  const reply = { choice: choice.key };
  if (push.revision) reply.revision = push.revision;
  const response = await fetch(`/exchanges/${push.id}/reply`, {
    method: "PUT",
    headers: { "content-type": "application/json", "hx-request": "true" },
    body: JSON.stringify(reply),
  });
  if (!response.ok) {
    await open(push);
  }
}

async function open(push) {
  const path = `/exchanges/${push.id}`;
  for (const client of await self.clients.matchAll({ type: "window" })) {
    if (new URL(client.url).pathname === path) {
      return client.focus();
    }
  }
  return self.clients.openWindow(path);
}
