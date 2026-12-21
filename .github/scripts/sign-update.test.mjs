import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createPublicKey, generateKeyPairSync, verify } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { manifest } from "./sign-update.mjs";

const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const repo = "sqlpxc/airhand";
const asset = () => Buffer.from("abc");

test("the shared desktop/Android fixture matches the publisher and verifies with its test public key", () => {
  const fixture = JSON.parse(readFileSync(new URL("test-update.json", import.meta.url)));
  const key = createPublicKey({ key: Buffer.from(fixture.key, "base64"), format: "der", type: "spki" });
  assert.equal(manifest(repo, "1.2.3", privateKey, asset).payload, fixture.payload);
  assert.ok(verify("sha256", Buffer.from(fixture.payload), key, Buffer.from(fixture.signature, "base64")));
});

test("release metadata and every installer are covered by the signature", () => {
  const { payload, signature } = manifest(repo, "1.2.3-rc.4", privateKey, asset);
  const signed = JSON.parse(payload);
  assert.equal(signed.prerelease, true);
  assert.equal(signed.assets["Airhand_1.2.3-rc.4_android.apk"].size, 3);
  const valid = (value) => verify("sha256", Buffer.from(value), publicKey, Buffer.from(signature, "base64"));
  assert.ok(valid(payload));
  assert.ok(!valid(payload.replace("true", "false")));
  assert.ok(!valid(payload.replace("ba78", "ffff")));
  assert.throws(() => manifest(repo, "1.2.3", privateKey, () => Buffer.alloc(0)));
});

test("release CLI: unsigned builds, mismatched keys and signing with a new key", (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "airhand-sign-"));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  const script = fileURLToPath(new URL("sign-update.mjs", import.meta.url));
  const env = { ...process.env, AIRHAND_UPDATE_REPO: repo, VERSION: "1.2.3",
    AIRHAND_UPDATE_PUBLIC_KEY: "", AIRHAND_UPDATE_PRIVATE_KEY: "" };
  const run = (...args) => execFileSync(process.execPath, [script, ...args], { env, stdio: "pipe", encoding: "utf8" });
  const output = join(tmp, "Airhand-update.json");
  run("sign", tmp);
  assert.ok(!existsSync(output));
  const pem = join(tmp, "private.pem");
  env.AIRHAND_UPDATE_PUBLIC_KEY = run("keygen", pem).trim();
  assert.throws(() => run("keygen", pem)); // Never silently replace the previous key.
  run("check");
  for (const name of Object.keys(JSON.parse(manifest(repo, env.VERSION, privateKey, asset).payload).assets)) {
    writeFileSync(join(tmp, name), asset());
  }
  assert.throws(() => run("sign", tmp));
  env.AIRHAND_UPDATE_PRIVATE_KEY = privateKey.export({ type: "pkcs8", format: "pem" });
  assert.throws(() => run("sign", tmp));
  env.AIRHAND_UPDATE_PRIVATE_KEY = readFileSync(pem, "utf8");
  run("sign", tmp);
  const { payload, signature } = JSON.parse(readFileSync(output));
  const key = createPublicKey({ key: Buffer.from(env.AIRHAND_UPDATE_PUBLIC_KEY, "base64"), format: "der", type: "spki" });
  assert.ok(verify("sha256", Buffer.from(payload), key, Buffer.from(signature, "base64")));
});
