// What the pages do for ongoing exchanges, beyond transom.js: they say
// each exchange's times in the browser's own time zone and day, ask before
// they end an exchange, hold a live redraw while the person answers, and
// ask the service worker to redraw a notification that still shows.

// The server's words for how long something lasted, and for a time on the
// clock, which say the time's day when it is not today. The rules match
// the server's own, in server/src/web/ongoing.rs.
function duration(seconds) {
  if (seconds < 3600) return `${Math.max(1, Math.floor(seconds / 60))}m`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h`;
  return `${Math.floor(seconds / 86400)}d`;
}

const sameDay = (one, other) => one.toDateString() === other.toDateString();

// A time on the clock: the time today, the weekday and the time within
// the next 6 days, and the date and the time after that.
function clock(at, now) {
  const time = at.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const day = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const days = Math.round((day(at) - day(now)) / 86400000);
  if (days === 0) return time;
  const date = days >= 1 && days <= 6 ? { weekday: "short" } : { month: "short", day: "numeric" };
  return `${at.toLocaleDateString(undefined, date)} ${time}`;
}

function ordinal(n) {
  const suffix = n % 100 >= 11 && n % 100 <= 13 ? "th" : { 1: "st", 2: "nd", 3: "rd" }[n % 10] ?? "th";
  return `${n}${suffix}`;
}

// How long ago, after a verb: "rose to urgent 2m ago", from how a row
// says a time, which transom.js's `ago` gives.
function since(relative) {
  if (relative === "now") return "just now";
  if (relative === "Yesterday") return "yesterday";
  return /^\d+[mh]$/.test(relative) ? `${relative} ago` : relative;
}

// "for 40m", "until 3:00 PM", "rose to urgent 2m ago", and how many times
// a key's situation started in the browser's own day, once at least 2
// did: "3rd time today" for the open one, and "2 times today" for the
// ended ones.
function sayOngoing() {
  const now = new Date();
  for (const time of document.querySelectorAll("time.for, time.until, time.ago")) {
    const at = new Date(time.dateTime);
    if (Number.isNaN(at.getTime())) continue;
    time.title = at.toLocaleString(undefined, { dateStyle: "full", timeStyle: "short" });
    if (time.classList.contains("for")) time.textContent = `for ${duration((now - at) / 1000)}`;
    else if (time.classList.contains("until")) time.textContent = `until ${clock(at, now)}`;
    else time.textContent = since(ago(at, now));
  }
  for (const episodes of document.querySelectorAll(".episodes[data-starts]")) {
    const today = episodes.dataset.starts.split(" ")
      .filter((start) => sameDay(new Date(start), now)).length;
    const open = episodes.hasAttribute("data-open");
    let words = "";
    if (today >= 2) words = open ? `${ordinal(today)} time today` : `${today} times today`;
    episodes.textContent = words && ` · ${words}`;
  }
}
sayOngoing();
document.addEventListener("htmx:afterSettle", sayOngoing);
setInterval(sayOngoing, 60000);

// End asks first, in place of End, whom it ends for. A live redraw waits
// while it asks, so the question stays until the person answers it.
document.addEventListener("click", (event) => {
  const ask = event.target.closest("[data-end-ask]");
  const cancel = event.target.closest("[data-end-cancel]");
  if (!ask && !cancel) return;
  const actions = event.target.closest(".actions");
  const asking = actions.querySelector(".end-confirm");
  actions.querySelector("[data-end-ask]").hidden = Boolean(ask);
  asking.hidden = Boolean(cancel);
  (ask ? asking.querySelector("[data-end]") : actions.querySelector("[data-end-ask]")).focus();
  setTimeout(redrawWhenIdle);
});

// An end that did not reach the server keeps its question, which says so,
// and its End sends it again. One the server took redraws the page, which
// its event stream may not, since the stream closes as the exchange ends.
document.addEventListener("htmx:afterRequest", (event) => {
  const end = event.detail.elt;
  if (!end.matches?.("[data-end]")) return;
  const asking = end.closest(".end-confirm");
  if (event.detail.successful) {
    asking.hidden = true;
    htmx.trigger("#exchange", "sse:exchange");
    return;
  }
  asking.querySelector("span").textContent = refusal(event.detail.xhr);
});

// Why an end failed, in words. A proxy in front of transom may answer
// with a page of its own, which still says the end failed.
function refusal(xhr) {
  if (xhr.status === 0) return "Not ended yet: transom cannot be reached. End again?";
  try {
    const reason = JSON.parse(xhr.responseText).error;
    if (reason) return `Not ended: ${reason}`;
  } catch {
    // Not transom's own answer; the status says what there is to say.
  }
  return `Not ended: the server answered ${xhr.status}. End again?`;
}

// An exchange's page draws each revision as it arrives, but not while the
// person writes a reply or answers End's question, which a redraw would
// throw away. It draws the latest revision once they are done.
let held = null;

function busy(exchange) {
  const box = exchange.querySelector("form.answer textarea");
  const typing = box && (box === document.activeElement || box.value.trim());
  return Boolean(typing || exchange.querySelector(".end-confirm:not([hidden])"));
}

document.addEventListener("htmx:confirm", (event) => {
  const exchange = event.detail.elt;
  if (exchange.id !== "exchange" || event.detail.verb !== "get" || !busy(exchange)) return;
  event.preventDefault();
  held = event.detail;
});

function redrawWhenIdle() {
  const exchange = document.getElementById("exchange");
  if (!held || !exchange || busy(exchange)) return;
  const redraw = held;
  held = null;
  redraw.issueRequest(true);
}

// Focus has moved on only after focusout ends, so that check waits a turn.
for (const name of ["focusout", "input"]) {
  document.addEventListener(name, () => setTimeout(redrawWhenIdle));
}

// A reply the server answered, taken or refused, leaves nothing in the
// box to keep, and transom.js shows a refused one where the reply goes.
document.addEventListener("htmx:afterRequest", (event) => {
  const form = event.detail.elt;
  const answered = event.detail.successful || event.detail.xhr.status === 409;
  if (!form.matches?.("form.answer") || !answered) return;
  form.reset();
  form.querySelector("[data-needs-text]").disabled = true;
  setTimeout(redrawWhenIdle);
});

// A notification that still shows is redrawn with each revision the page
// hears of. The server sends no push for a revision that makes no sound,
// so the page tells the service worker, which redraws only a notification
// that the person has not dismissed.
document.addEventListener("htmx:sseMessage", (event) => {
  if (event.detail.type !== "exchange") return;
  const view = JSON.parse(event.detail.data);
  if (view.ongoing) navigator.serviceWorker?.controller?.postMessage({ redraw: view });
});
