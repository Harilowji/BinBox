// Unit tests for real src/terminal/osc133.ts (OSC 133 Shell Integration)
import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

console.log("=== KIEM TRA OSC 133 PARSER (real src/terminal/osc133.ts) ===");

class FakeXtermTerminal {
  constructor() {
    this.cursorY = 0;
    this.baseY = 0;
    this.viewportY = 0;
    this.lines = [];
    this.oscHandlers = new Map();
    this.disposedCount = 0;
    this.scrolledTo = null;
    this.scrolledBottom = 0;
  }

  get parser() {
    return {
      registerOscHandler: (code, cb) => {
        this.oscHandlers.set(code, cb);
        return {
          dispose: () => {
            this.disposedCount += 1;
            this.oscHandlers.delete(code);
          },
        };
      },
    };
  }

  get buffer() {
    return {
      active: {
        cursorY: this.cursorY,
        baseY: this.baseY,
        viewportY: this.viewportY,
        getLine: (y) =>
          y >= 0 && y < this.lines.length
            ? { translateToString: () => this.lines[y] ?? "" }
            : undefined,
      },
    };
  }

  emitOsc133(payload) {
    const handler = this.oscHandlers.get(133);
    if (handler) handler(payload);
  }

  scrollToLine(line) {
    this.scrolledTo = line;
    this.viewportY = line;
  }

  scrollToBottom() {
    this.scrolledBottom += 1;
  }
}

const dir = mkdtempSync(join(tmpdir(), "binbox-osc133-check-"));
try {
  const out = join(dir, "osc133.mjs");
  await build({
    entryPoints: ["src/terminal/osc133.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: out,
    logLevel: "warning",
  });
  const { Osc133Tracker } = await import(pathToFileURL(out).href);

  const term = new FakeXtermTerminal();
  const runningHistory = [];
  let promptCount = 0;
  let lastBlocksSnapshot = [];
  const tracker = new Osc133Tracker(
    term,
    (blocks) => {
      lastBlocksSnapshot = blocks;
    },
    (cmd) => {
      runningHistory.push(cmd);
    },
    () => {
      promptCount += 1;
    },
  );

  // Command 1: success with payload containing semicolons
  term.cursorY = 0;
  term.emitOsc133("A");
  term.lines[0] = "PS D:\\BinBox> echo a; echo b";
  term.emitOsc133("B");
  term.cursorY = 1;
  term.lines[1] = "a";
  term.lines[2] = "b";
  term.emitOsc133("C;echo a; echo b");
  term.cursorY = 3;
  term.emitOsc133("D;0");

  assert.equal(promptCount, 1);
  assert.deepEqual(runningHistory, ["echo a; echo b", null]);
  assert.equal(lastBlocksSnapshot.length, 1);
  assert.equal(lastBlocksSnapshot[0].status, "success");
  assert.equal(lastBlocksSnapshot[0].exitCode, 0);
  assert.equal(tracker.getBlockCommand(lastBlocksSnapshot[0]), "echo a; echo b");
  assert.equal(tracker.getBlockOutput(lastBlocksSnapshot[0]), "a\nb");

  // Command 2: error exit 101 without C payload (reads from buffer)
  term.cursorY = 4;
  term.emitOsc133("A");
  term.lines[4] = "PS D:\\BinBox> cargo test";
  term.emitOsc133("B");
  term.cursorY = 5;
  term.lines[5] = "error[E0308]: mismatched types";
  term.emitOsc133("C");
  term.cursorY = 6;
  term.emitOsc133("D;101");

  const blocks = tracker.getBlocks();
  assert.equal(blocks.length, 2);
  assert.equal(blocks[1].status, "error");
  assert.equal(blocks[1].exitCode, 101);
  assert.equal(tracker.getBlockCommand(blocks[1]), "PS D:\\BinBox> cargo test");
  assert.equal(tracker.getBlockOutput(blocks[1]), "error[E0308]: mismatched types");

  // Jump navigation
  term.viewportY = 6;
  tracker.jumpToPreviousCommand();
  assert.equal(term.scrolledTo, 4);
  tracker.jumpToPreviousCommand();
  assert.equal(term.scrolledTo, 0);
  tracker.jumpToNextCommand();
  assert.equal(term.scrolledTo, 4);
  tracker.jumpToNextCommand();
  assert.equal(term.scrolledBottom, 1);

  // Bounded block metadata (512 max)
  for (let i = 0; i < 600; i += 1) {
    term.cursorY = i + 7;
    term.emitOsc133("A");
    term.emitOsc133("D;0");
  }
  const capped = tracker.getBlocks();
  assert.equal(capped.length, 512);
  assert.equal(capped.at(-1).id, "cmd_602");

  // dispose() unregisters OSC handler and stops callbacks
  const prevRunningLen = runningHistory.length;
  tracker.dispose();
  tracker.dispose();
  assert.equal(term.disposedCount, 1, "dispose() must unregister handler once");
  term.emitOsc133("A");
  term.emitOsc133("C;should-not-fire");
  term.emitOsc133("D;0");
  assert.equal(runningHistory.length, prevRunningLen, "disposed tracker must not fire callbacks");

  console.log("PASS: Real Osc133Tracker lifecycle, callbacks, jumping, capping, and disposal passed!");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
