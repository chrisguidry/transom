// The New message page: whom it is to, the draft, and sending it once.
// It is a module, so its names stay apart from the other scripts' own.

const writing = document.getElementById("writing");
const form = writing.querySelector("form");
const to = form.elements.to;
const message = form.elements.body;
const kind = form.elements.kind;
const send = form.querySelector("button[type=submit]");
const contacts = [...form.querySelectorAll(".contacts a")];
const list = form.querySelector(".contacts");
let sending = false;

// The name typed, without its @. Every name is in lowercase, and a phone
// may begin one with a capital.
const named = () => to.value.trim().replace(/^@/, "").toLowerCase();

// Drafts stay in the tab until they are sent, so a page loaded again, such
// as after signing in again, still has its own, and writing to someone
// else loses nothing. A draft's key is drawn once for what it says and
// goes with every try, so a second click, or a try after an answer that
// was lost, makes no second message. A change makes another message, which
// has a key of its own.
const DRAFTS = `transom-drafts-@${writing.dataset.me}`;
const drafts = () => JSON.parse(sessionStorage.getItem(DRAFTS)) ?? [];
const said = () => JSON.stringify([named(), message.value, kind.value]);
let draft = { key: null, said: null };

// Keeps the page's draft after the others, or forgets it once it says
// nothing.
function keep(says = message.value.trim()) {
  const others = drafts().filter((kept) => kept.key !== draft.key);
  if (draft.said !== said()) {
    const drawn = crypto.getRandomValues(new Uint8Array(16));
    const key = [...drawn].map((byte) => byte.toString(16).padStart(2, "0")).join("");
    draft = { key, said: said() };
  }
  sessionStorage.setItem(DRAFTS, JSON.stringify(says ? [...others, draft] : others));
}

// Brings back the draft for whoever is named, or the last one when no one
// is.
function restore() {
  const theirs = (kept) => !named() || JSON.parse(kept.said)[0] === named();
  const kept = drafts().filter(theirs).at(-1);
  if (!kept) return;
  const [name, body, asked] = JSON.parse(kept.said);
  to.value = name && `@${name}`;
  message.value = body;
  kind.value = asked;
  draft = kept;
}

// Shows the contacts that what is typed could mean, or the first few until
// something is, and none once it is one of them, whose picture then goes
// beside the name. A name that is no
// contact's may still be someone's, whom transom asks first.
const FIRST_CONTACTS = 8;

function narrow() {
  const typed = named();
  const most = typed ? contacts.length : FIRST_CONTACTS;
  const chosen = contacts.find((contact) => contact.dataset.name === typed);
  let shown = 0;
  for (const contact of contacts) {
    const matches = !chosen && shown < most && contact.textContent.toLowerCase().includes(typed);
    contact.parentElement.hidden = !matches;
    if (matches) shown += 1;
  }
  if (list) list.hidden = shown === 0;
  const picture = chosen?.querySelector(".avatar").cloneNode(true);
  form.querySelector(".chosen-picture").replaceChildren(...(picture ? [picture] : []));
  const stranger = typed && !chosen && (shown === 0 || document.activeElement === message);
  const note = stranger ? `If @${typed} has not allowed you, your message waits until they do.` : "";
  const says = form.querySelector("#to-note");
  if (says.textContent !== note) says.textContent = note;
}

function ready() {
  send.disabled = sending || !named() || !message.value.trim();
}

function refuse(field, reason) {
  form.querySelector("#to-refusal").textContent = field === to ? reason : "";
  if (field === to) form.querySelector("#to-note").textContent = "";
  form.querySelector("#message-refusal").textContent = field === message ? reason : "";
  form.querySelector(".unsent").textContent = field === send ? reason : "";
  for (const each of [to, message]) {
    if (each === field) each.setAttribute("aria-invalid", "true");
    else each.removeAttribute("aria-invalid");
  }
  if (field === to || field === message) field.focus();
}

form.addEventListener("input", (event) => {
  if (event.target === to || event.target === message) refuse(null);
  keep();
  narrow();
  ready();
});
// Going on to an empty message brings back what was left for the one named.
message.addEventListener("focus", () => {
  if (named() && !message.value) restore();
  narrow();
  ready();
});

// Choosing a contact fills in its name and goes on to the message. A
// click that opens the link somewhere else is left to the browser.
list?.addEventListener("click", (event) => {
  const contact = event.target.closest("a");
  if (!contact || event.ctrlKey || event.metaKey || event.shiftKey) return;
  event.preventDefault();
  to.value = `@${contact.dataset.name}`;
  to.dispatchEvent(new Event("input", { bubbles: true }));
  message.focus();
});

// The arrows move between the name and the contacts under it, and Enter
// in the name goes on to the message, since the form is not done yet.
form.querySelector(".picker").addEventListener("keydown", (event) => {
  if (event.target === to && event.key === "Enter") {
    event.preventDefault();
    message.focus();
  }
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const stops = [to, ...contacts.filter((contact) => !contact.parentElement.hidden)];
  const next = stops[stops.indexOf(event.target) + (event.key === "ArrowDown" ? 1 : -1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
});

// The request goes to the recipient's own URL with the message's fields:
// an empty prompt asks for an answer, and no prompt asks for none.
form.addEventListener("htmx:configRequest", (event) => {
  if (sending) {
    event.preventDefault();
    return;
  }
  keep();
  const { detail } = event;
  detail.path = `/@${encodeURIComponent(named())}`;
  detail.headers["Idempotency-Key"] = draft.key;
  // The server refuses it when the browser has signed in as someone else
  // since the page was opened.
  detail.headers["Transom-From"] = `@${writing.dataset.me}`;
  detail.timeout = 30000;
  for (const field of ["to", "kind"]) detail.formData.delete(field);
  if (kind.value === "ask") detail.formData.set("prompt", "");
  sending = true;
  refuse(null);
  ready();
});

form.addEventListener("htmx:afterRequest", (event) => {
  const { xhr } = event.detail;
  if (event.detail.successful) {
    // The page goes to the message it made, and Send stays off until then.
    keep(false);
    window.location.assign(xhr.getResponseHeader("Location"));
    return;
  }
  sending = false;
  ready();
  refuse(...refusal(xhr));
});

// Why a message was not sent, and the field that can be changed for it.
// The server names a name it cannot use with 400 or 404, and refuses one
// that does not listen with 403. A proxy in front of transom may answer
// with a page of its own, and Send tries again.
function refusal(xhr) {
  if (xhr.status === 0) return [send, "Not sent yet: transom cannot be reached. Send again?"];
  let reason;
  try {
    reason = JSON.parse(xhr.responseText).error;
  } catch {
    // Not transom's own answer; the status says what there is to say.
  }
  if (!reason || xhr.status >= 500) {
    return [send, `Not sent yet: the server answered ${xhr.status}. Send again?`];
  }
  return [[400, 403, 404].includes(xhr.status) ? to : message, `Not sent: ${reason}`];
}

// Going back to this page after a send shows the page as it was, with a
// Send that is off, so it starts again.
window.addEventListener("pageshow", (event) => {
  if (event.persisted) window.location.reload();
});

restore();
narrow();
ready();
if (named()) message.focus();
