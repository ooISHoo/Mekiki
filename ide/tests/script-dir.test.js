import assert from "node:assert/strict";
import test from "node:test";

import { scriptDir } from "../src/script-dir.js";

test("a script at a drive root keeps the root, not the drive-relative form", () => {
  assert.equal(scriptDir("C:\\x.rhai"), "C:\\");
  assert.equal(scriptDir("C:/x.rhai"), "C:/");
});

test("a script in a directory gets that directory", () => {
  assert.equal(scriptDir("C:\\a\\x.rhai"), "C:\\a");
  assert.equal(scriptDir("C:/a/b/x.rhai"), "C:/a/b");
  assert.equal(scriptDir("sub/x.rhai"), "sub");
  assert.equal(scriptDir("sub\\x.rhai"), "sub");
});

test("a UNC share keeps its root", () => {
  assert.equal(scriptDir("\\\\server\\share\\x.rhai"), "\\\\server\\share\\");
  assert.equal(scriptDir("\\\\server\\share\\a\\x.rhai"), "\\\\server\\share\\a");
});

test("a bare file name resolves to the current directory", () => {
  assert.equal(scriptDir("x.rhai"), ".");
});

test("a script at the root of the current drive keeps the separator", () => {
  assert.equal(scriptDir("/x.rhai"), "/");
  assert.equal(scriptDir("\\x.rhai"), "\\");
});
