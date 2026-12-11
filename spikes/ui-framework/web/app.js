/**
 * Spike SPA: home grid + FX drill-down + history BACK.
 * Talks to mock-engine.mjs or bridge.mjs over WebSocket (JSON lines).
 */

const WS_URL = new URLSearchParams(location.search).get("ws") || "ws://127.0.0.1:8765";

const HOME_TILES = [
  ["SYNTH", "#458588"],
  ["FM", "#8ec07c"],
  ["BR", "#7c6f64"],
  ["ENGINES", "#6d2a8a"],
  ["3D SPACE", "#076678"],
  ["DRUMS", "#98971a"],
  ["SEQ", "#b16286"],
  ["PADS", "#d79921"],
  ["KAOSS", "#fe8019"],
  ["CHORDS", "#cc241d"],
  ["ARP", "#d65d0e"],
  ["SONGS", "#689d6a"],
  ["LIBRARY", "#83a598"],
  ["PRESETS", "#7399a1"],
  ["FX", "#b16286"],
  ["EFFECTS", "#8ec07c"],
  ["MIX", "#fabd2f"],
  ["ENV", "#d3869b"],
  ["MAP", "#458588"],
  ["WAVE", "#5c6a5e"],
  ["DJ", "#af3a03"],
  ["SETTINGS", "#665c54"],
];

const state = {
  stack: ["home"],
  connected: false,
  preset: "mock preset",
  peak: 0,
  reverb: 0.45,
  delay: 0.28,
};

const els = {
  back: document.getElementById("btn-back"),
  title: document.getElementById("page-title"),
  preset: document.getElementById("preset-label"),
  peak: document.getElementById("peak-meter"),
  home: document.getElementById("page-home"),
  fx: document.getElementById("page-fx"),
  grid: document.getElementById("home-grid"),
  conn: document.getElementById("conn"),
  reverb: document.getElementById("slider-reverb"),
  reverbVal: document.getElementById("slider-reverb-value"),
  delay: document.getElementById("slider-delay"),
  delayVal: document.getElementById("slider-delay-value"),
};

let socket;
let reconnectTimer;

function page() {
  return state.stack[state.stack.length - 1];
}

function render() {
  const current = page();
  els.home.hidden = current !== "home";
  els.fx.hidden = current !== "fx";
  els.title.textContent = current === "home" ? "HOME" : "FX";
  els.back.disabled = state.stack.length <= 1;
  els.preset.textContent = state.preset;
  els.peak.style.width = `${Math.min(100, Math.max(0, state.peak * 100)).toFixed(1)}%`;
  els.reverb.value = String(state.reverb);
  els.reverbVal.textContent = state.reverb.toFixed(2);
  els.delay.value = String(state.delay);
  els.delayVal.textContent = state.delay.toFixed(2);
  els.conn.textContent = state.connected
    ? `connected · ${WS_URL}`
    : `disconnected · ${WS_URL}`;
  els.conn.classList.toggle("ok", state.connected);
  els.conn.classList.toggle("bad", !state.connected);
}

function navigate(next) {
  if (page() === next) return;
  state.stack.push(next);
  render();
}

function goBack() {
  if (state.stack.length <= 1) return;
  state.stack.pop();
  render();
}

function send(obj) {
  if (!socket || socket.readyState !== WebSocket.OPEN) return;
  socket.send(JSON.stringify(obj) + "\n");
}

function onMessage(raw) {
  const line = String(raw).trim();
  if (!line) return;
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  if (msg.type === "status" || msg.cmd === "status_reply" || msg.peak != null) {
    if (typeof msg.peak === "number") state.peak = msg.peak;
    if (typeof msg.preset === "string") state.preset = msg.preset;
    if (typeof msg.bpm === "number" && !msg.preset) {
      // live StatusReply has no preset field; keep label, update peak only
    }
    render();
    return;
  }
  if (msg.type === "hello_ok" || msg.protocol != null) {
    if (msg.preset) state.preset = msg.preset;
    render();
  }
}

function connect() {
  clearTimeout(reconnectTimer);
  els.conn.textContent = `connecting · ${WS_URL}`;
  socket = new WebSocket(WS_URL);
  socket.addEventListener("open", () => {
    state.connected = true;
    send({ cmd: "hello", protocol: 1, client: "ui-framework-web-spike" });
    send({ cmd: "status" });
    render();
  });
  socket.addEventListener("message", (ev) => onMessage(ev.data));
  socket.addEventListener("close", () => {
    state.connected = false;
    render();
    reconnectTimer = setTimeout(connect, 1000);
  });
  socket.addEventListener("error", () => {
    try {
      socket.close();
    } catch {
      /* ignore */
    }
  });
}

function buildHome() {
  els.grid.replaceChildren();
  for (const [title, color] of HOME_TILES) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "tile";
    btn.textContent = title;
    btn.style.background = color;
    btn.addEventListener("click", () => {
      if (title === "FX") navigate("fx");
    });
    els.grid.appendChild(btn);
  }
}

function wireControls() {
  els.back.addEventListener("click", goBack);
  els.reverb.addEventListener("input", () => {
    state.reverb = Number(els.reverb.value);
    els.reverbVal.textContent = state.reverb.toFixed(2);
    send({
      cmd: "fx",
      target: { kind: "bus" },
      param: "reverb_size",
      value: state.reverb,
    });
  });
  els.delay.addEventListener("input", () => {
    state.delay = Number(els.delay.value);
    els.delayVal.textContent = state.delay.toFixed(2);
    send({
      cmd: "fx",
      target: { kind: "bus" },
      param: "delay_time",
      value: state.delay,
    });
  });
}

buildHome();
wireControls();
render();
connect();

export { state, navigate, goBack, onMessage, page };
