#!/usr/bin/env node
/**
 * Desktop/CI stand-in for jambox-engine control IPC over WebSocket.
 * Speaks the same line-delimited JSON shapes the real engine uses for
 * hello / status / fx — enough for the spike screens.
 */
import { WebSocketServer } from "ws";

const PORT = Number(process.env.SPIKE_WS_PORT || 8765);

const state = {
  protocol: 1,
  preset: "mock preset",
  peak: 0.12,
  bpm: 120,
  reverb_size: 0.45,
  delay_time: 0.28,
  xruns: 0,
};

const wss = new WebSocketServer({ host: "127.0.0.1", port: PORT });
console.log(`[mock-engine] ws://127.0.0.1:${PORT}`);

function send(ws, obj) {
  ws.send(JSON.stringify(obj) + "\n");
}

function handleLine(ws, line) {
  const raw = line.trim();
  if (!raw) return;
  let msg;
  try {
    msg = JSON.parse(raw);
  } catch (err) {
    send(ws, { type: "error", error: String(err) });
    return;
  }

  switch (msg.cmd) {
    case "hello":
      send(ws, {
        type: "hello_ok",
        protocol: state.protocol,
        preset: state.preset,
        client: msg.client || "unknown",
      });
      break;
    case "status":
      send(ws, {
        type: "status",
        peak: state.peak,
        bpm: state.bpm,
        preset: state.preset,
        xruns: state.xruns,
        reverb_size: state.reverb_size,
        delay_time: state.delay_time,
      });
      break;
    case "fx": {
      const param = msg.param;
      const value = Number(msg.value);
      if (param === "reverb_size") state.reverb_size = value;
      if (param === "delay_time") state.delay_time = value;
      // Nudge peak so UI shows engine → UI feedback after a slider move.
      state.peak = Math.min(1, 0.15 + value * 0.7);
      send(ws, {
        type: "status",
        peak: state.peak,
        bpm: state.bpm,
        preset: state.preset,
        xruns: state.xruns,
        reverb_size: state.reverb_size,
        delay_time: state.delay_time,
        ack: { cmd: "fx", param, value },
      });
      break;
    }
    default:
      send(ws, { type: "error", error: `unsupported cmd: ${msg.cmd}` });
  }
}

wss.on("connection", (ws) => {
  let buf = "";
  ws.on("message", (data) => {
    buf += data.toString();
    let idx;
    while ((idx = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, idx);
      buf = buf.slice(idx + 1);
      handleLine(ws, line);
    }
    // Also accept a single JSON object without trailing newline (browser tests).
    if (buf.trim().startsWith("{") && buf.trim().endsWith("}")) {
      handleLine(ws, buf);
      buf = "";
    }
  });
});

// Idle peak wander so the meter proves engine → UI without user input.
setInterval(() => {
  state.peak = 0.08 + Math.random() * 0.18;
  for (const client of wss.clients) {
    if (client.readyState === 1) {
      send(client, {
        type: "status",
        peak: state.peak,
        bpm: state.bpm,
        preset: state.preset,
        xruns: state.xruns,
      });
    }
  }
}, 500);
