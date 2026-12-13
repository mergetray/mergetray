#!/usr/bin/env python3
"""Build and exercise two signed, ad-hoc macOS apps without touching installed apps."""
import argparse
import functools
import http.server
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import threading
import time

REPO = Path(__file__).resolve().parent.parent
BASE = REPO / "target/local-updater"
APP = "MergeTray Updater Test.app"
OLD, NEW = "0.1.0", "0.1.1"


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def build():
    if platform.system() != "Darwin":
        raise SystemExit("This experiment requires macOS.")
    BASE.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="run-", dir=BASE))
    root.chmod(0o700)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    key = root / "updater.key"
    # signer output may include private material. Never log or print it.
    subprocess.run(["pnpm", "--filter", "desktop", "tauri", "signer", "generate",
                    "--ci", "--password", "", "--write-keys", str(key)],
                   cwd=REPO, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    key.chmod(0o600)
    public = key.with_suffix(".key.pub").read_text().strip()
    env = {**os.environ, "TAURI_SIGNING_PRIVATE_KEY": str(key),
           "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": ""}
    # No Apple credentials are needed or supplied by this experiment.
    for name in ("APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_SIGNING_IDENTITY",
                 "APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID", "APPLE_API_KEY",
                 "APPLE_API_ISSUER", "APPLE_API_KEY_PATH"):
        env.pop(name, None)
    for version in (OLD, NEW):
        config = root / f"config-{version}.json"
        write_json(config, {
            "productName": "MergeTray Updater Test", "version": version,
            "identifier": "com.mergetray.app.updater-test",
            "app": {"windows": [{"title": "MergeTray Updater Test", "width": 1320,
                                  "height": 860, "visible": True}]},
            "plugins": {"deep-link": {"desktop": {"schemes": ["mergetray-updater-test"]}},
                        "updater": {"pubkey": public,
                                    "endpoints": [f"http://127.0.0.1:{port}/latest.json"],
                                    "dangerousInsecureTransportProtocol": True}},
            "bundle": {"createUpdaterArtifacts": True, "macOS": {"signingIdentity": "-"}},
        })
        print(f"Building isolated version {version}…", flush=True)
        subprocess.run(["pnpm", "build:app", "--ci", "--bundles", "app", "--features",
                        "local-updater-test", "--config", str(config), "--", "--locked"],
                       cwd=REPO, env=env, check=True)
        bundle = REPO / "target/release/bundle/macos"
        destination = root / version
        destination.mkdir()
        shutil.copytree(bundle / APP, destination / APP, symlinks=True)
        shutil.copy2(bundle / f"{APP}.tar.gz", destination)
        shutil.copy2(bundle / f"{APP}.tar.gz.sig", destination)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(destination / APP)], check=True)
    feed = root / "feed"
    feed.mkdir()
    shutil.copy2(root / NEW / f"{APP}.tar.gz", feed / "update.tar.gz")
    manifest = {"version": NEW, "notes": "Local signed updater experiment.",
                "platforms": {f"darwin-{'aarch64' if platform.machine() == 'arm64' else 'x86_64'}": {
                    "url": f"http://127.0.0.1:{port}/update.tar.gz",
                    "signature": (root / NEW / f"{APP}.tar.gz.sig").read_text().strip()}}}
    write_json(root / "manifest.json", manifest)
    write_json(root / "test.json", {"port": port})
    write_json(feed / "latest.json", manifest)
    print(f"Prepared test files in {root}", flush=True)
    return root


def server(root):
    port = json.loads((root / "test.json").read_text())["port"]
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(root / "feed"))
    return http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)


def launch(root, name):
    case = Path(tempfile.mkdtemp(prefix=f"{name}-", dir=root))
    app = case / APP
    shutil.copytree(root / OLD / APP, app, symlinks=True)
    # macOS Unix-domain sockets need a short absolute data path.
    data = Path(tempfile.mkdtemp(prefix="mtupd-", dir="/private/tmp"))
    (case / "data-path.txt").write_text(str(data) + "\n")
    env = {**os.environ, "MERGETRAY_DATA_DIR": str(data)}
    # Test identity only. The path argument also survives LaunchServices restart.
    with (case / "app.log").open("w") as log:
        process = subprocess.Popen([str(app / "Contents/MacOS/mergetray"),
                                    f"--local-update-data-dir={data}", "--local-update-smoke"],
                                   cwd=case, env=env, stdout=log, stderr=subprocess.STDOUT)
    return process, case, data


def wait_for(path, process, log):
    deadline = time.monotonic() + 150
    while time.monotonic() < deadline:
        if path.exists():
            return json.loads(path.read_text())
        if process.poll() is not None and process.returncode != 0:
            raise RuntimeError(f"Test app exited with {process.returncode}. Inspect {log}")
        time.sleep(0.2)
    # Terminate only the process this test launched, never a name-based kill.
    if process.poll() is None:
        process.terminate()
    raise RuntimeError(f"Timed out waiting for {path}. Inspect {log}")


def verify(root):
    manifest = json.loads((root / "manifest.json").read_text())
    platform_key = next(iter(manifest["platforms"]))
    httpd = server(root)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    try:
        for name in ("bad-signature", "missing-download", "upgrade"):
            candidate = json.loads(json.dumps(manifest))
            entry = candidate["platforms"][platform_key]
            if name == "bad-signature":
                # Validly encoded signature for different bytes, signed by the same test key.
                entry["signature"] = (root / OLD / f"{APP}.tar.gz.sig").read_text().strip()
            elif name == "missing-download":
                entry["url"] = entry["url"].replace("update.tar.gz", "missing.tar.gz")
            write_json(root / "feed/latest.json", candidate)
            process, case, data = launch(root, name)
            version = NEW if name == "upgrade" else OLD
            result = wait_for(data / f"smoke-{version}.json", process, case / "app.log")
            # The initial process exits on restart; the new process writes the NEW report.
            process.wait(timeout=20)
            actual = plistlib.loads((case / APP / "Contents/Info.plist").read_bytes())["CFBundleShortVersionString"]
            with sqlite3.connect(data / "mergetray.sqlite") as db:
                actions = db.execute("SELECT kind, status, error_message FROM actions ORDER BY rowid").fetchall()
                streams = db.execute("SELECT title, intent FROM streams").fetchall()
            assert streams == [("Updater smoke data", "Preserve across restart")], streams
            if name == "upgrade":
                assert actual == NEW and result["status"]["currentVersion"] == NEW and result["status"]["phase"] == "up_to_date", result
                assert ("update_and_restart", "succeeded", None) in actions, actions
                assert sum(kind == "check_for_updates" and state == "succeeded" for kind, state, _ in actions) == 2, actions
            else:
                assert actual == OLD and result["status"]["phase"] == "failed", result
                assert any(kind == "update_and_restart" and state == "failed" for kind, state, _ in actions), actions
                expected = "signature" if name == "bad-signature" else "404"
                assert expected in result["error"].lower(), result
            subprocess.run(["codesign", "--verify", "--deep", "--strict", str(case / APP)], check=True)
            write_json(case / "evidence.json", {"installedVersion": actual, "result": result,
                                               "actions": actions, "streams": streams})
            print(f"PASS {name}: packaged version {actual}; evidence {case / 'evidence.json'}", flush=True)
    finally:
        write_json(root / "feed/latest.json", manifest)
        httpd.shutdown()
        httpd.server_close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--verify", type=Path, help="Verify previously built packages in a new set of case directories")
    group.add_argument("--serve", type=Path, help="Serve a prepared feed for manual Settings testing")
    group.add_argument("--prepare-only", action="store_true", help="Build both packages and the feed without launching")
    args = parser.parse_args()
    if args.serve:
        with server(args.serve.resolve()) as httpd:
            print(f"Serving loopback feed on {httpd.server_address}. Ctrl-C to stop.", flush=True)
            httpd.serve_forever()
    else:
        root = args.verify.resolve() if args.verify else build()
        if not args.prepare_only:
            verify(root)


if __name__ == "__main__":
    main()
