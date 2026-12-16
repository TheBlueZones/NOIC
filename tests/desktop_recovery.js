"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const recovery = require("../desktop/recovery");
const root = fs.mkdtempSync(path.join(os.tmpdir(), "freehand-recovery-test-"));
const dir = path.join(root, "profile");
const file = path.join(dir, "draft-recovery.json");
try {
  recovery.save(file, { "noic.drafts": { a: "first", b: "other" }, "noic.sideWidth": "300" });
  assert.equal(fs.statSync(dir).mode & 0o777, 0o700);
  recovery.save(file, { "noic.drafts": { a: "latest" } });
  recovery.ack(file, { "noic.drafts": { a: "first", b: "other" }, "noic.sideWidth": "300" });
  assert.deepEqual(recovery.read(file), { "noic.drafts": { a: "latest" } });
  recovery.ack(file, { "noic.drafts": { a: "latest" } });
  assert.deepEqual(recovery.read(file), {});
  assert.throws(() => recovery.save(file, { credentials: "forbidden" }));
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  // Corrupt, disallowed-key, and oversized recovery files are quarantined instead of looping on startup.
  fs.writeFileSync(file, "{broken json");
  assert.deepEqual(recovery.read(file), {});
  assert.equal(fs.existsSync(file), false);
  assert.ok(fs.readdirSync(dir).some((name) => name.startsWith("draft-recovery.json.rejected-")));

  fs.writeFileSync(file, JSON.stringify({ "freehand.drafts": { a: "old" }, "noic.drafts": { b: "keep" } }));
  assert.deepEqual(recovery.read(file), { "noic.drafts": { b: "keep" } });
  assert.deepEqual(JSON.parse(fs.readFileSync(file, "utf8")), { "noic.drafts": { b: "keep" } });

  fs.writeFileSync(file, JSON.stringify({ "freehand.drafts": { a: "old" } }));
  assert.deepEqual(recovery.read(file), {});
  assert.equal(fs.existsSync(file), false);

  const fd = fs.openSync(file, "w", 0o600);
  try { fs.ftruncateSync(fd, 96_000_001); } finally { fs.closeSync(fd); }
  assert.deepEqual(recovery.read(file), {});
  assert.equal(fs.existsSync(file), false);
} finally { fs.rmSync(root, { recursive: true, force: true }); }
