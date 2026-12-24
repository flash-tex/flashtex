/* The pages as slides, one at a time (`flashtex web`, `flashtex preview`):
   #slide-3 is the third of them. A page of ours gives
   - slides: the elements of its pages, each an <img> and what lies over it;
   - notes: what the speaker reads, by slide;
   - goal(a): the slide a link goes to, from 0 (or a promise of it), and
     what is no number for one that leaves the document;
   and, if it has something to do then, ready(n) before slide n is seen,
   began() and ended(). */
function presenting({ slides, notes, goal, ready, began, ended }) {
  const $ = id => document.getElementById(id), root = document.documentElement, look = root.classList;
  let at = -1, typed = "", leaving = false, awake = null, resting = 0;
  let desk = null, clock = { run: 0, since: 0 };       // (the speaker's window)
  const full = () => document.fullscreenElement || document.webkitFullscreenElement;
  const enlarge = () => {
    const ask = root.requestFullscreen || root.webkitRequestFullscreen;
    if (ask) Promise.resolve(ask.call(root)).catch(() => {});
  };
  const reduce = () => (document.exitFullscreen || document.webkitExitFullscreen).call(document);
  function place(hash) {
    // (a page in someone's frame may not name its place)
    try { history.replaceState(null, "", hash || location.pathname + location.search); } catch {}
  }
  const cover = c => { look.toggle("black", c === "black"); look.toggle("white", c === "white"); };

  function show(n) {
    if (!slides.length) return;
    n = Math.max(0, Math.min(n, slides.length - 1));
    if (at < 0) {
      look.add("show");
      clock = { run: 0, since: Date.now() };
      navigator.wakeLock?.request("screen").then(l => { awake = l; }, () => {});
      began?.();
    }
    at = n; typed = "";
    cover("");
    again();
    slides[n].tabIndex = -1;
    slides[n].focus({ preventScroll: true });
    place(`#slide-${n + 1}`);
  }
  /* The slide, as the pages are now: there may be others than before. */
  function again() {
    if (at < 0) return;
    if (!slides.length) return end();
    if (at >= slides.length) return show(at);
    slides.forEach((s, i) => {
      s.classList.toggle("on", i === at);
      s.classList.toggle("near", Math.abs(i - at) === 1);
    });
    for (const n of [at, at + 1, at - 1]) if (slides[n]) ready?.(n);
    $("at").textContent = `${at + 1} / ${slides.length}`;
    tell();
  }
  function end() {
    if (at < 0) return;
    const s = slides[at];
    at = -1;
    look.remove("show", "moved");
    cover("");
    slides.forEach(s => { s.classList.remove("on", "near"); s.removeAttribute("tabindex"); });
    if (full()) reduce();
    awake?.release(); awake = null;
    desk?.close(); desk = null;
    place("");
    ended?.();
    s?.scrollIntoView({ block: "center" });
  }

  /* What a key or a button does. */
  function act(what) {
    const covered = look.contains("black") || look.contains("white");
    if (covered && ["on", "back", "enter"].includes(what)) return cover("");
    if (what === "enter") what = typed ? "typed" : "on";
    ({
      on: () => { if (at < slides.length - 1) show(at + 1); },
      back: () => { if (at > 0) show(at - 1); },
      first: () => show(0),
      last: () => show(slides.length - 1),
      typed: () => show(parseInt(typed, 10) - 1),
      black: () => cover(look.contains("black") ? "" : "black"),
      white: () => cover(look.contains("white") ? "" : "white"),
      full: () => { if (full()) { leaving = true; reduce(); } else enlarge(); },
      speaker, end,
      pause: () => { clock = clock.since ? { run: gone(), since: 0 } : { run: clock.run, since: Date.now() }; tick(); },
      reset: () => { clock = { run: 0, since: Date.now() }; tick(); },
    })[what]();
  }
  const KEYS = {
    " ": "on", ArrowRight: "on", ArrowDown: "on", PageDown: "on", Enter: "enter",
    ArrowLeft: "back", ArrowUp: "back", PageUp: "back", Backspace: "back", Home: "first", End: "last",
    b: "black", ".": "black", w: "white", ",": "white", f: "full", s: "speaker", t: "pause", r: "reset", Escape: "end",
  };
  function key(e) {
    if (at < 0 || e.ctrlKey || e.metaKey || e.altKey) return;
    if (/^[0-9]$/.test(e.key)) { typed = (typed + e.key).slice(-4); return; }
    let what = KEYS[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (!what) return;
    // (a button that has the focus is pressed by these)
    if (e.target.closest?.("button") && (e.key === " " || e.key === "Enter")) return;
    if (e.key === " " && e.shiftKey) what = "back";
    e.preventDefault();
    act(what);
  }
  document.addEventListener("keydown", key);

  function moved() {
    look.add("moved");
    clearTimeout(resting);
    resting = setTimeout(() => look.remove("moved"), 2000);
  }
  document.addEventListener("mousemove", e => { if (at >= 0 && (e.movementX || e.movementY)) moved(); });
  $("bar").addEventListener("click", e => {
    const b = e.target.closest("button");
    if (b) { act(b.dataset.do); if (at >= 0) moved(); if (at >= 0) slides[at].focus({ preventScroll: true }); }
  });
  const main = document.querySelector("main");
  let from = null, swiped = false;
  main.addEventListener("touchstart", e => { from = e.touches.length === 1 ? e.touches[0] : null; swiped = false; }, { passive: true });
  main.addEventListener("touchend", e => {
    if (at < 0 || !from) return;
    const to = e.changedTouches[0], x = to.clientX - from.clientX, y = to.clientY - from.clientY;
    swiped = Math.hypot(x, y) > 40;
    if (swiped && Math.abs(x) > Math.abs(y)) act(x < 0 ? "on" : "back");
    moved();
  }, { passive: true });
  main.addEventListener("click", async e => {
    if (at < 0) return;
    const a = e.target.closest("a");
    if (a && !a.getAttribute("href").startsWith("#")) { a.target = "_blank"; a.rel = "noopener"; return; }
    e.preventDefault();
    if (swiped) { swiped = false; return; }
    if (a) {
      const to = await goal(a);
      if (to >= 0 && at >= 0) show(to);
      return;
    }
    const touch = matchMedia("(hover: none)").matches;
    act(touch && e.clientX < innerWidth / 4 ? "back" : "on");
  });
  main.addEventListener("contextmenu", e => { if (at >= 0 && !e.target.closest("a")) { e.preventDefault(); act("back"); } });
  /* Esc leaves the full screen and is no key then: the show ends with it. */
  for (const e of ["fullscreenchange", "webkitfullscreenchange"]) document.addEventListener(e, () => {
    if (full()) return;
    if (!leaving) end();
    leaving = false;
  });
  document.addEventListener("visibilitychange", () => {
    if (at >= 0 && !document.hidden) navigator.wakeLock?.request("screen").then(l => { awake = l; }, () => {});
  });

  /* The speaker's window: this slide, the next, the notes and a clock. */
  const gone = () => clock.run + (clock.since ? Date.now() - clock.since : 0);
  function speaker() {
    if (desk && !desk.closed) { desk.close(); desk = null; return; }
    // (a browser leaves the full screen for a new window)
    leaving = !!full();
    setTimeout(() => { leaving = false; }, 1000);
    desk = open("", "", "popup,width=1100,height=700");
    if (!desk) { leaving = false; $("at").textContent = "Allow pop-ups"; return; }
    const d = desk.document;
    d.title = document.title;
    d.documentElement.lang = "en";
    const style = d.importNode(document.querySelector("style"), true);
    style.nonce = document.querySelector("style").nonce;
    d.head.append(style);
    d.body.className = "speaker";
    d.body.innerHTML = `<div id="now"></div><aside><div id="next"></div><article></article></aside>
      <footer><b></b><button data-do="pause"></button><button data-do="reset">Reset</button><span id="hour"></span><span></span></footer>`;
    d.addEventListener("keydown", key);
    d.addEventListener("click", e => { const b = e.target.closest("button"); if (b) { act(b.dataset.do); b.blur(); } });
    const timer = desk.setInterval(tick, 250);
    desk.addEventListener("pagehide", () => clearInterval(timer));
    tell();
  }
  function tell() {
    if (!desk || desk.closed || at < 0) return;
    const d = desk.document;
    const copy = (id, n) => {
      const box = d.getElementById(id), was = box.querySelector("img");
      const src = slides[n]?.querySelector("img")?.src;
      if (!src) return box.replaceChildren();
      if (was?.src === src) return;
      const s = d.createElement("section"), img = d.createElement("img");
      for (const v of ["--w", "--h"]) s.style.setProperty(v, slides[n].style.getPropertyValue(v));
      img.alt = ""; img.src = src;
      s.append(img);
      box.replaceChildren(s);
    };
    copy("now", at);
    copy("next", at + 1);
    const a = d.querySelector("article"), said = notes[at] || "";
    if (a.textContent !== said || a.dataset.of !== String(at)) { a.textContent = said; a.scrollTop = 0; }
    a.dataset.of = at; a.lang = root.lang;
    d.querySelector("footer span:last-child").textContent = `${at + 1} / ${slides.length}`;
    tick();
  }
  function tick() {
    if (!desk || desk.closed) return;
    const s = Math.floor(gone() / 1000), two = n => String(n).padStart(2, "0"), d = desk.document;
    const b = d.querySelector("b");
    b.textContent = s < 3600 ? `${Math.floor(s / 60)}:${two(s % 60)}` : `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
    b.className = clock.since ? "" : "still";
    d.querySelector("[data-do=pause]").textContent = clock.since ? "Pause" : "Resume";
    d.getElementById("hour").textContent = new Date().toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  }
  addEventListener("pagehide", () => desk?.close());

  /* Pages wider than high are slides. */
  function offer() {
    const wide = slides[0]?.style;
    $("present").hidden = !(wide && +wide.getPropertyValue("--w") > +wide.getPropertyValue("--h"));
  }
  offer();
  // (no full screen in a frame that may have none: VS Code's)
  $("bar").querySelector("[data-do=full]").hidden = !(document.fullscreenEnabled || document.webkitFullscreenEnabled);
  $("present").onclick = () => { show(reading()); enlarge(); };
  function reading() {
    const n = slides.findIndex(s => s.getBoundingClientRect().bottom > innerHeight / 2);
    return n < 0 ? slides.length - 1 : n;
  }
  function named() {
    const n = /^#slide-(\d+)$/.exec(location.hash);
    if (n) show(n[1] - 1);
  }
  addEventListener("hashchange", named);
  addEventListener("resize", again);
  return { show, named, again, tell, offer, get at() { return at; } };
}
