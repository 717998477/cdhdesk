// The clients verify the UTF-8 bytes of payload, never a re-serialization of the JSON.
// Only the publish step needs the private key. Never use the Android signing key here.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const platforms = [
  "windows-x64-setup.exe", "macos-arm64.dmg", "macos-x64.dmg",
  "linux-x64.deb", "linux-arm64.deb", "android.apk",
];

function publicKey(key) {
  if (key.asymmetricKeyType !== "ec" || key.asymmetricKeyDetails.namedCurve !== "prime256v1") {
    throw new Error("Expected a P-256 update signing key");
  }
  return key.export({ format: "der", type: "spki" }).toString("base64");
}

export function manifest(repo, version, privateKey, readAsset) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo) || !/^\d+\.\d+\.\d+(-rc\.\d+)?$/.test(version)) {
    throw new Error("Invalid update repository or version");
  }
  const assets = {};
  for (const platform of platforms) {
    const name = `Airhand_${version}_${platform}`;
    const file = readAsset(name);
    if (!file.length || file.length > 512 * 1024 * 1024) throw new Error(`Invalid size: ${name}`);
    assets[name] = { size: file.length, sha256: createHash("sha256").update(file).digest("hex") };
  }
  const payload = JSON.stringify({
    format: "airhand-update-v1", repo, version, prerelease: version.includes("-"), assets,
  });
  const signature = sign("sha256", Buffer.from(payload), privateKey);
  if (!verify("sha256", Buffer.from(payload), createPublicKey(privateKey), signature)) {
    throw new Error("Could not verify the update signature");
  }
  return { payload, signature: signature.toString("base64") };
}

function main() {
  const [command, path] = process.argv.slice(2);
  if (command === "keygen" && path) {
    const pair = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
    writeFileSync(path, pair.privateKey.export({ format: "pem", type: "pkcs8" }), { flag: "wx", mode: 0o600 });
    console.log(publicKey(pair.publicKey));
    return;
  }
  const { AIRHAND_UPDATE_PUBLIC_KEY: pub, AIRHAND_UPDATE_PRIVATE_KEY: pem, AIRHAND_UPDATE_REPO: repo, VERSION } = process.env;
  if (command === "check") {
    if (!pub) {
      console.warn("::warning::No update signing key configured: direct GitHub updates only");
    } else if (publicKey(createPublicKey({ key: Buffer.from(pub, "base64"), format: "der", type: "spki" })) !== pub) {
      throw new Error("Invalid AIRHAND_UPDATE_PUBLIC_KEY");
    }
    return;
  }
  if (command !== "sign" || !path) throw new Error("Usage: sign-update.mjs keygen <private.pem> | check | sign <dist>");
  if (!pub && !pem) return; // Unsigned forks retain direct GitHub updates only.
  if (!pub || !pem) throw new Error("Set both AIRHAND_UPDATE_PUBLIC_KEY and AIRHAND_UPDATE_PRIVATE_KEY");
  const key = createPrivateKey(pem);
  if (publicKey(createPublicKey(key)) !== pub) throw new Error("Update signing keys do not match");
  const signed = manifest(repo, VERSION, key, (name) => readFileSync(join(path, name)));
  writeFileSync(join(path, "Airhand-update.json"), JSON.stringify(signed) + "\n", { flag: "wx" });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
