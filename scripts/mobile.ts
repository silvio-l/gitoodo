// Native phone app (src-mobile, docs/mobile.md "Native app"): runs the Tauri CLI on the phone
// app's crate instead of the desktop's src-tauri, and builds, installs and starts the app on an
// iOS simulator or an Android emulator. Unsigned (simulator) or with the Android debug key.
//
//   node scripts/mobile.ts tauri <tauri args>   Tauri CLI for src-mobile (`npm run tauri:mobile`)
//   node scripts/mobile.ts ios                  build for the simulator, install, start
//   node scripts/mobile.ts android              build a debug APK, install on the emulator, start
//   node scripts/mobile.ts release ios          store build: IPA into target/mobile/
//   node scripts/mobile.ts release android      store build: AAB into target/mobile/
//
// Release builds (docs/mobile.md "Release"; fastlane's ios and android lanes call them) are
// unsigned unless the release process provides a signature: APPLE_DEVELOPMENT_TEAM signs and
// exports the IPA for App Store Connect, src-mobile/gen/android/keystore.properties or
// GITOODO_ANDROID_KEYSTORE signs the AAB (app/build.gradle.kts). `--target <t>` limits the build
// to one Rust target (the mobile gate builds aarch64 only); without it Android builds every ABI.
//
// GITOODO_IOS_SIMULATOR (name or UDID) picks the simulator, otherwise a booted iPhone or the
// newest available one. GITOODO_ANDROID_AVD picks the emulator image, otherwise a running
// emulator or the first image `emulator -list-avds` names. ANDROID_HOME and NDK_HOME default to
// the Android Studio places (newest NDK).

import { spawnSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const app = join(root, "src-mobile");
const conf = JSON.parse(readFileSync(join(app, "tauri.conf.json"), "utf8")) as {
  identifier: string;
  productName: string;
  version: string;
};
const arm = process.arch === "arm64";

function fail(message: string): never {
  console.error(`mobile: ${message}`);
  process.exit(1);
}

function run(cmd: string, args: readonly string[], env: NodeJS.ProcessEnv = process.env): void {
  const result = spawnSync(cmd, args, {
    stdio: "inherit",
    env,
    shell: process.platform === "win32",
  });
  if (result.error !== undefined) fail(`${cmd}: ${result.error.message}`);
  if (result.status !== 0) fail(`${cmd} ${args.join(" ")} exited with ${String(result.status)}`);
}

function read(cmd: string, args: readonly string[], env: NodeJS.ProcessEnv = process.env): string {
  const result = spawnSync(cmd, args, { encoding: "utf8", env });
  if (result.error !== undefined) fail(`${cmd}: ${result.error.message}`);
  if (result.status !== 0) fail(`${cmd} ${args.join(" ")}: ${result.stderr.trim()}`);
  return result.stdout;
}

// The Tauri CLI finds src-tauri on its own; these point it at the phone app and keep the
// frontend (package.json, Vite) at the repository root. Xcode's and Gradle's build steps call
// back through `npm run tauri:mobile`, so they get the same.
function tauriEnv(): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    TAURI_APP_PATH: app,
    TAURI_FRONTEND_PATH: root,
  };
  // The Tauri CLI writes the signing team only into the app's build
  // configurations, and xcodebuild sees only TAURI_* variables; the push
  // extension reads its team from this one (src-mobile/gen/apple/project.yml).
  const team = env.APPLE_DEVELOPMENT_TEAM;
  if (team && !env.TAURI_APPLE_DEVELOPMENT_TEAM) env.TAURI_APPLE_DEVELOPMENT_TEAM = team;
  return env;
}

function tauri(args: readonly string[], env: NodeJS.ProcessEnv = tauriEnv()): void {
  const bin = join(
    root,
    "node_modules",
    ".bin",
    process.platform === "win32" ? "tauri.cmd" : "tauri",
  );
  run(bin, args, env);
}

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

// --- iOS ---------------------------------------------------------------------------------------

interface Simulator {
  udid: string;
  name: string;
  state: string;
}

function simulator(): Simulator {
  const listed = JSON.parse(
    read("xcrun", ["simctl", "list", "devices", "available", "--json"]),
  ) as {
    devices: Record<string, Simulator[]>;
  };
  const ios = Object.entries(listed.devices)
    .filter(([runtime]) => runtime.includes(".iOS-"))
    .sort(([a], [b]) => b.localeCompare(a, "en", { numeric: true }))
    .flatMap(([, devices]) => devices);
  const wanted = process.env.GITOODO_IOS_SIMULATOR;
  const pick =
    wanted !== undefined && wanted !== ""
      ? ios.find((d) => d.udid === wanted || d.name === wanted)
      : (ios.find((d) => d.state === "Booted" && d.name.startsWith("iPhone")) ??
        ios.find((d) => d.name.startsWith("iPhone")));
  return (
    pick ??
    fail(
      wanted
        ? `no available simulator "${wanted}"`
        : "no iPhone simulator (Xcode → Settings → Components)",
    )
  );
}

// Shows the simulator's screen: Simulator.app in older Xcode, DeviceHub.app in Xcode 27 (seen
// with 27.2). Without either the simulator runs headless, and the app starts all the same.
function showSimulator(device: Simulator): void {
  const developer = read("xcode-select", ["-p"]).trim();
  const apps = [
    join(developer, "Applications", "Simulator.app"),
    join(dirname(developer), "Applications", "DeviceHub.app"),
  ];
  const ui = apps.find((path) => existsSync(path));
  if (ui === undefined) {
    console.log(`mobile: no Simulator.app or DeviceHub.app; ${device.name} runs without a window`);
    return;
  }
  const args = ui.endsWith("Simulator.app") ? ["--args", "-CurrentDeviceUDID", device.udid] : [];
  run("open", ["-a", ui, ...args]);
}

function ios(): void {
  if (process.platform !== "darwin") fail("iOS builds need macOS with Xcode");
  const target = arm ? "aarch64-sim" : "x86_64";
  // Simulator builds need no signature; --no-sign keeps Xcode from asking for a team.
  tauri(["ios", "build", "--target", target, "--debug", "--no-sign", "--ci"]);
  const bundle = join(
    app,
    "gen",
    "apple",
    "build",
    arm ? "arm64-sim" : "x86_64",
    `${conf.productName}.app`,
  );
  if (!existsSync(bundle)) fail(`no app at ${bundle}`);
  const device = simulator();
  if (device.state !== "Booted") run("xcrun", ["simctl", "boot", device.udid]);
  showSimulator(device);
  run("xcrun", ["simctl", "install", device.udid, bundle]);
  run("xcrun", ["simctl", "launch", "--terminate-running-process", device.udid, conf.identifier]);
  console.log(`mobile: ${conf.productName} runs on ${device.name} (${device.udid})`);
}

// --- Android -----------------------------------------------------------------------------------

function androidEnv(): NodeJS.ProcessEnv {
  const env = tauriEnv();
  const sdk =
    env.ANDROID_HOME ??
    env.ANDROID_SDK_ROOT ??
    (process.platform === "darwin"
      ? join(homedir(), "Library", "Android", "sdk")
      : process.platform === "win32"
        ? join(env.LOCALAPPDATA ?? homedir(), "Android", "Sdk")
        : join(homedir(), "Android", "Sdk"));
  if (!existsSync(sdk)) fail(`no Android SDK at ${sdk} (set ANDROID_HOME)`);
  env.ANDROID_HOME = sdk;
  if (env.NDK_HOME === undefined) {
    const ndks = existsSync(join(sdk, "ndk"))
      ? readdirSync(join(sdk, "ndk")).sort((a, b) => b.localeCompare(a, "en", { numeric: true }))
      : [];
    const newest = ndks[0] ?? fail(`no NDK in ${join(sdk, "ndk")} (sdkmanager "ndk;<version>")`);
    env.NDK_HOME = join(sdk, "ndk", newest);
  }
  return env;
}

function tool(env: NodeJS.ProcessEnv, ...parts: string[]): string {
  const path =
    join(env.ANDROID_HOME ?? "", ...parts) + (process.platform === "win32" ? ".exe" : "");
  return existsSync(path)
    ? path
    : fail(`missing ${path} (Android SDK: sdkmanager "${parts[0] ?? ""}")`);
}

function runningEmulator(adb: string): string | undefined {
  return read(adb, ["devices"])
    .split("\n")
    .map((line) => line.split("\t"))
    .find(([serial, state]) => serial?.startsWith("emulator-") === true && state === "device")?.[0];
}

async function emulator(env: NodeJS.ProcessEnv, adb: string): Promise<string> {
  const wanted = env.GITOODO_ANDROID_AVD;
  const running = runningEmulator(adb);
  if (running !== undefined && (wanted === undefined || wanted === "")) return running;
  const binary = tool(env, "emulator", "emulator");
  const avds = read(binary, ["-list-avds"])
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l !== "" && !l.startsWith("INFO"));
  const avd =
    (wanted !== undefined && wanted !== "" ? avds.find((a) => a === wanted) : avds[0]) ??
    fail(
      wanted
        ? `no emulator image "${wanted}" (emulator -list-avds)`
        : "no emulator image: create one with avdmanager or Android Studio (docs/mobile.md)",
    );
  spawn(binary, ["-avd", avd, "-no-snapshot-save"], { detached: true, stdio: "ignore" }).unref();
  for (let waited = 0; waited < 180; waited += 2) {
    const serial = runningEmulator(adb);
    if (
      serial !== undefined &&
      read(adb, ["-s", serial, "shell", "getprop", "sys.boot_completed"]).trim() === "1"
    ) {
      return serial;
    }
    await pause(2000);
  }
  return fail(`emulator ${avd} did not boot within 3 minutes`);
}

async function android(): Promise<void> {
  const env = androidEnv();
  const adb = tool(env, "platform-tools", "adb");
  // One ABI keeps the build short: the emulator runs the host's architecture.
  tauri(
    ["android", "build", "--debug", "--apk", "--target", arm ? "aarch64" : "x86_64", "--ci"],
    env,
  );
  const apk = join(
    app,
    "gen",
    "android",
    "app",
    "build",
    "outputs",
    "apk",
    "universal",
    "debug",
    "app-universal-debug.apk",
  );
  if (!existsSync(apk)) fail(`no APK at ${apk}`);
  const serial = await emulator(env, adb);
  run(adb, ["-s", serial, "install", "-r", apk]);
  run(adb, ["-s", serial, "shell", "am", "start", "-n", `${conf.identifier}/.MainActivity`]);
  console.log(`mobile: ${conf.productName} runs on ${serial}`);
}

// --- Store builds ------------------------------------------------------------------------------

function releaseDir(): string {
  const dir = join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "mobile");
  mkdirSync(dir, { recursive: true });
  return dir;
}

function option(args: readonly string[], name: string): string | undefined {
  const at = args.indexOf(name);
  return at === -1 ? undefined : (args[at + 1] ?? fail(`${name} needs a value`));
}

// Every path below `dir` whose name ends in `suffix`, at most `depth` levels down; .app bundles
// are directories, so they are matched by name and not entered.
function find(dir: string, suffix: string, depth = 6): string[] {
  if (depth < 0 || !existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.name.endsWith(suffix)) return [path];
    return entry.isDirectory() ? find(path, suffix, depth - 1) : [];
  });
}

function releaseIos(args: readonly string[]): string {
  if (process.platform !== "darwin") fail("iOS builds need macOS with Xcode");
  const team = process.env.APPLE_DEVELOPMENT_TEAM;
  const signed = team !== undefined && team !== "";
  const build = join(app, "gen", "apple", "build");
  // A stale IPA or app of an earlier build must never be taken for this one.
  rmSync(build, { recursive: true, force: true });
  const target = option(args, "--target") ?? "aarch64";
  const out = join(
    releaseDir(),
    `${conf.productName}-${conf.version}-ios${signed ? "" : "-unsigned"}.ipa`,
  );
  rmSync(out, { force: true });
  if (signed) {
    tauri(["ios", "build", "--target", target, "--export-method", "app-store-connect", "--ci"]);
    const ipa = find(build, ".ipa")[0] ?? fail(`no IPA below ${build}`);
    copyFileSync(ipa, out);
  } else {
    // Without a team Xcode cannot sign: build the device app unsigned and wrap it as an IPA
    // (Payload/<app>.app in a zip). It proves the device build; the release process signs it.
    tauri(["ios", "build", "--target", target, "--no-sign", "--ci"]);
    const bundle =
      find(build, `${conf.productName}.app`).find((p) => !p.includes("-sim")) ??
      fail(`no ${conf.productName}.app below ${build}`);
    const stage = join(releaseDir(), "ipa-stage");
    rmSync(stage, { recursive: true, force: true });
    mkdirSync(join(stage, "Payload"), { recursive: true });
    run("ditto", [bundle, join(stage, "Payload", `${conf.productName}.app`)]);
    run("ditto", ["-c", "-k", "--sequesterRsrc", "--keepParent", join(stage, "Payload"), out]);
    rmSync(stage, { recursive: true, force: true });
  }
  return out;
}

function releaseAndroid(args: readonly string[]): string {
  const env = androidEnv();
  const keystore = env.GITOODO_ANDROID_KEYSTORE;
  const signed =
    (keystore !== undefined && keystore !== "") ||
    existsSync(join(app, "gen", "android", "keystore.properties"));
  const target = option(args, "--target");
  const outputs = join(app, "gen", "android", "app", "build", "outputs", "bundle");
  rmSync(outputs, { recursive: true, force: true });
  tauri(["android", "build", "--aab", ...(target ? ["--target", target] : []), "--ci"], env);
  const aab = find(outputs, ".aab")[0] ?? fail(`no AAB below ${outputs}`);
  const out = join(
    releaseDir(),
    `${conf.productName}-${conf.version}-android${signed ? "" : "-unsigned"}.aab`,
  );
  copyFileSync(aab, out);
  return out;
}

function release(args: readonly string[]): void {
  const [platform, ...rest] = args;
  const out =
    platform === "ios"
      ? releaseIos(rest)
      : platform === "android"
        ? releaseAndroid(rest)
        : fail("usage: node scripts/mobile.ts release ios|android [--target <rust target>]");
  console.log(`mobile: ${out}`);
}

const [command, ...rest] = process.argv.slice(2);
switch (command) {
  case "tauri":
    tauri(rest);
    break;
  case "ios":
    ios();
    break;
  case "android":
    await android();
    break;
  case "release":
    release(rest);
    break;
  default:
    fail("usage: node scripts/mobile.ts tauri <args> | ios | android | release ios|android");
}
