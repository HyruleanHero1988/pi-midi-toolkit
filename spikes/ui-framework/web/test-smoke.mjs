#!/usr/bin/env node
/**
 * Headless smoke for the spike protocol + navigation contract.
 * Does not need a display. Boots mock-engine, drives hello/status/fx,
 * and asserts engine → UI peak feedback + a tiny history-stack model.
 */
import { spawn } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import WebSocket from "ws";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const PORT = 18765 + Math.floor(Math.random() * 1000);
const WS_URL = `ws://127.0.0.1:${PORT}`;

function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}

function waitOpen(ws, ms = 3000) {
  return new Promise((resolve, reject) => {
    const t = setTimeout(() => reject(new Error("ws open timeout")), ms);
    ws.once("open", () => {
      clearTimeout(t);
      resolve();
    });
    ws.once("error", (err) => {
      clearTimeout(t);
      reject(err);
    });
  });
}

function request(ws, obj, predicate, ms = 3000) {
  return new Promise((resolve, reject) => {
    const t = setTimeout(() => reject(new Error(`timeout waiting for ${JSON.stringify(obj)}`)), ms);
    const onMsg = (data) => {
      const lines = String(data).split("\n").filter(Boolean);
      for (const line of lines) {
        let msg;
        try {
          msg = JSON.parse(line);
        } catch {
          continue;
        }
        if (predicate(msg)) {
          clearTimeout(t);
          ws.off("message", onMsg);
          resolve(msg);
          return;
        }
      }
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify(obj) + "\n");
  });
}

/** Mirrors app.js history stack — the routing bug the spike is meant to kill. */
function historyModel() {
  const stack = ["home"];
  return {
    page: () => stack[stack.length - 1],
    push(next) {
      stack.push(next);
    },
    back() {
      if (stack.length > 1) stack.pop();
    },
    depth: () => stack.length,
  };
}

async function main() {
  const child = spawn(process.execPath, ["mock-engine.mjs"], {
    cwd: __dirname,
    env: { ...process.env, SPIKE_WS_PORT: String(PORT) },
    stdio: ["ignore", "pipe", "pipe"],
  });

  let stderr = "";
  child.stderr.on("data", (d) => {
    stderr += d.toString();
  });

  try {
    await sleep(300);
    const ws = new WebSocket(WS_URL);
    await waitOpen(ws);

    const hello = await request(
      ws,
      { cmd: "hello", protocol: 1, client: "smoke" },
      (m) => m.type === "hello_ok"
    );
    assert(hello.preset === "mock preset", "hello should carry preset label");

    const status = await request(ws, { cmd: "status" }, (m) => m.type === "status");
    assert(typeof status.peak === "number", "status.peak required for meter");

    const afterFx = await request(
      ws,
      {
        cmd: "fx",
        target: { kind: "bus" },
        param: "reverb_size",
        value: 0.8,
      },
      (m) => m.type === "status" && m.ack && m.ack.param === "reverb_size"
    );
    assert(afterFx.reverb_size === 0.8, "slider value must stick on engine");
    assert(afterFx.peak > status.peak * 0.5, "engine → UI peak update after slider");

    const nav = historyModel();
    assert(nav.page() === "home", "start on home");
    nav.push("fx");
    assert(nav.page() === "fx", "drill into FX");
    nav.back();
    assert(nav.page() === "home", "BACK returns home");
    assert(nav.depth() === 1, "BACK pops history");

    ws.close();
    console.log("ok — web spike smoke passed");
  } finally {
    child.kill("SIGTERM");
    await sleep(100);
    if (stderr.trim()) {
      // mock-engine is quiet on stderr; keep for failures
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
