// A last-mile write-ahead copy for renderer changes made while the local HTTP service is unavailable.
const fs = require("node:fs");
const path = require("node:path");
const LIMIT = 96_000_000;
const allowed = (key) => typeof key === "string" && key.startsWith("noic.") && key.length <= 200;
const object = (value) => value && typeof value === "object" && !Array.isArray(value);
function quarantine(file) {
  try {
    if (!fs.existsSync(file)) return null;
    const target = `${file}.rejected-${Date.now()}`;
    fs.renameSync(file, target);
    return target;
  } catch {
    return null;
  }
}
function read(file) {
  try {
    const stat = fs.statSync(file);
    if (!stat.isFile() || stat.size > LIMIT) { quarantine(file); return {}; }
    const data = JSON.parse(fs.readFileSync(file, "utf8"));
    if (!object(data)) { quarantine(file); return {}; }
    const entries = Object.entries(data);
    const valid = entries.filter(([key]) => allowed(key));
    if (valid.length !== entries.length) {
      quarantine(file);
      if (!valid.length) return {};
      const cleaned = Object.fromEntries(valid);
      write(file, cleaned);
      return cleaned;
    }
    return data;
  } catch (error) {
    if (error && error.code !== "ENOENT") quarantine(file);
    return {};
  }
}
function write(file, data) {
  const encoded = JSON.stringify(data);
  if (Buffer.byteLength(encoded) > LIMIT) throw new Error("Draft recovery storage exceeds 96 MB");
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  fs.writeFileSync(file + ".tmp", encoded, { mode: 0o600 });
  fs.renameSync(file + ".tmp", file);
}
function save(file, changes) {
  if (!object(changes)) throw new Error("Invalid UI preference changes");
  const data = read(file);
  for (const [key, value] of Object.entries(changes)) {
    if (!allowed(key)) throw new Error("Invalid UI preference key");
    data[key] = object(value) ? { ...(object(data[key]) ? data[key] : {}), ...value } : value;
  }
  write(file, data);
}
function ack(file, changes) {
  if (!object(changes)) return;
  const data = read(file);
  for (const [key, value] of Object.entries(changes)) {
    if (object(value) && object(data[key])) {
      for (const [part, entry] of Object.entries(value)) {
        if (JSON.stringify(data[key][part]) === JSON.stringify(entry)) delete data[key][part];
      }
      if (!Object.keys(data[key]).length) delete data[key];
    } else if (data[key] === value) delete data[key];
  }
  write(file, data);
}
module.exports = { read, save, ack, quarantine };
