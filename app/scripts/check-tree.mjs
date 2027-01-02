import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const dir = mkdtempSync(join(tmpdir(), "binbox-tree-check-"));
try {
  const out = join(dir, "tree.mjs");
  await build({
    entryPoints: ["src/layout/tree.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: out,
    logLevel: "warning",
  });
  const {
    MIN_RATIO,
    clampRatio,
    insertAtRoot,
    leaf,
    leaves,
    moveLeafTo,
    moveLeafToRoot,
    nextLeaf,
    removeLeaf,
    setRatio,
    splitAt,
    swapLeaves,
  } = await import(pathToFileURL(out).href);

  console.log("--- TEST D2 & D3: Layout Tree Engine (real src/layout/tree.ts) ---");

  // 1. Single leaf & clampRatio edge cases
  const t1 = leaf("p1");
  assert.deepEqual(leaves(t1), ["p1"]);
  assert.deepEqual(leaves(null), []);
  assert.equal(nextLeaf(t1, "p1", 1), "p1");
  assert.equal(nextLeaf(t1, "p1", -1), "p1");
  assert.equal(nextLeaf(null, "p1", 1), null);
  assert.equal(clampRatio(Number.NaN), 0.5, "NaN ratio must fall back to 0.5");
  assert.equal(clampRatio(Number.POSITIVE_INFINITY), 0.5, "Infinity ratio must fall back to 0.5");

  // 2. Row split & duplicate key protection
  const t2 = splitAt(t1, "p1", "row", "p2");
  assert.equal(t2.kind, "split");
  assert.equal(t2.dir, "row");
  assert.equal(t2.ratio, 0.5);
  assert.deepEqual(leaves(t2), ["p1", "p2"]);
  assert.equal(splitAt(t2, "p1", "row", "p2"), t2, "splitAt must reject duplicate leaf keys");
  assert.equal(nextLeaf(t2, "p1", 1), "p2");
  assert.equal(nextLeaf(t2, "p2", 1), "p1");
  assert.equal(nextLeaf(t2, "p1", -1), "p2");

  // 3. Nested col split
  const t3 = splitAt(t2, "p2", "col", "p3");
  assert.deepEqual(leaves(t3), ["p1", "p2", "p3"]);
  assert.equal(nextLeaf(t3, "p1", 1), "p2");
  assert.equal(nextLeaf(t3, "p2", 1), "p3");
  assert.equal(nextLeaf(t3, "p3", 1), "p1");

  // 4. Ratio clamping & reference stability
  const t3Min = setRatio(t3, [], 0.05);
  assert.equal(t3Min.ratio, MIN_RATIO);
  assert.equal(setRatio(t3Min, [], 0.01), t3Min, "unchanged clamped ratio must preserve reference");

  const t3Max = setRatio(t3, [], 0.99);
  assert.equal(t3Max.ratio, 1 - MIN_RATIO);

  const t3Sub = setRatio(t3, ["b"], 0.3);
  assert.equal(t3Sub.b.ratio, 0.3);

  // 5. swapLeaves, moveLeafTo, insertAtRoot, moveLeafToRoot
  const swapped = swapLeaves(t3, "p1", "p3");
  assert.deepEqual(leaves(swapped), ["p3", "p2", "p1"]);
  assert.equal(swapLeaves(t3, "p1", "missing"), t3);

  const movedLeft = moveLeafTo(t3, "p3", "p1", "left");
  assert.deepEqual(leaves(movedLeft), ["p3", "p1", "p2"]);
  const movedCenter = moveLeafTo(t3, "p1", "p2", "center");
  assert.deepEqual(leaves(movedCenter), ["p2", "p1", "p3"]);
  assert.equal(moveLeafTo(t3, "p1", "p1", "right"), t3);
  assert.equal(moveLeafTo(t3, "missing", "p1", "right"), t3);

  const atRoot = moveLeafToRoot(t3, "p3", "top");
  assert.equal(atRoot.kind, "split");
  assert.equal(atRoot.dir, "col");
  assert.deepEqual(leaves(atRoot), ["p3", "p1", "p2"]);
  assert.equal(moveLeafToRoot(t1, "p1", "left"), t1, "single leaf moveLeafToRoot must be no-op");
  assert.equal(insertAtRoot(t2, "p1", "right"), t2, "insertAtRoot must reject duplicate keys");

  // 6. Removing leaves collapses parent splits cleanly
  const t4 = removeLeaf(t3, "p3");
  assert.deepEqual(leaves(t4), ["p1", "p2"]);
  assert.equal(t4.b.kind, "leaf");
  assert.equal(t4.b.key, "p2");

  const t5 = removeLeaf(t4, "p2");
  assert.deepEqual(t5, leaf("p1"));
  assert.equal(removeLeaf(t5, "p1"), null);
  assert.equal(removeLeaf(t3, "p999"), t3);

  console.log("PASS: All layout tree engine tests passed against real src/layout/tree.ts!");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
