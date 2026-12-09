# Jodd Orchestrator — Workflow & Verification Templates

Ready-to-adapt templates referenced from `SKILL.md`.

---

## Template A — Pre-Plan Multi-Angle Research Fan-Out (`run_workflow`)

Use before drafting a complex Phase plan when a feature spans Rust, MCP, Svelte, and protocol docs.

```python
phase("research")

# (role, model_tier, prompt)
angles = [
    ("Rust backend & SQLite", "flash", "Inspect src-tauri/src/db.rs, sync/reconcile, and backend capabilities relevant to: " + args["goal"] + ". Return file paths, line numbers, invariants, and risks."),
    ("MCP parity", "flash", "Inspect jodd-mcp/src/ for tools, schemas, and write-scope guards relevant to: " + args["goal"] + ". Return exact tool changes needed."),
    ("Svelte 5 UI & tokens", "flash", "Inspect src/lib/components/, src/lib/stores/, DESIGN.md, and src/lib/designGuards.test.ts for: " + args["goal"] + ". Return component wiring and token constraints."),
    ("Gotchas & specs", "flash_lite", "Read relevant entries in docs/GOTCHAS.md and docs/superpowers/specs/ for: " + args["goal"] + ". Return every pitfall that must not be regressed."),
]

schema = {
    "type": "object",
    "properties": {
        "files": {"type": "array", "items": {"type": "string"}},
        "findings": {"type": "array", "items": {"type": "string"}},
        "risks": {"type": "array", "items": {"type": "string"}},
    },
    "required": ["files", "findings", "risks"],
}

results = await parallel(
    angles,
    lambda item: agent(
        item[2],
        schema=schema,
        role=item[0],
        type_name="research",
        workspace="inherit",
        model=item[1],
    ),
)

for (title, _, _), res in zip(angles, results):
    log(f"=== {title} ===")
    for f in res["findings"]:
        log(f"- {f}")
```

---

## Template B — Multi-Track Implementation + Review Pipeline (`run_workflow`)

Use when an approved plan cleanly splits into independent tracks (e.g. Rust core vs Frontend UI) followed by a unified review pass.

```python
phase("implement")

tracks = args["tracks"]  # list of {"role": str, "prompt": str, "model": "inherit"|"flash"|"pro"}
impl_schema = {
    "type": "object",
    "properties": {
        "branch": {"type": "string"},
        "changed_files": {"type": "array", "items": {"type": "string"}},
        "tests_run": {"type": "string"},
        "summary": {"type": "string"},
    },
    "required": ["changed_files", "tests_run", "summary"],
}

# Use workspace="share" so parallel authors never collide on working files.
# Never assign two tracks to edit the same hot shared file (NoteEditor, Sidebar, App, lib.rs, db.rs).
impls = await parallel(
    tracks,
    lambda t: agent(
        t["prompt"] + "\nRun relevant unit tests before finishing. Do not commit or push.",
        schema=impl_schema,
        role=t["role"],
        type_name="self",
        workspace="share",
        model=t.get("model", "inherit"),
    ),
)

phase("review")

review_schema = {
    "type": "object",
    "properties": {
        "blocking_issues": {"type": "array", "items": {"type": "string"}},
        "non_blocking": {"type": "array", "items": {"type": "string"}},
    },
    "required": ["blocking_issues", "non_blocking"],
}

review = await agent(
    f"Review these implementation summaries against AGENTS.md, DESIGN.md, and docs/GOTCHAS.md:\n{impls}",
    schema=review_schema,
    role="Cross-track Reviewer",
    type_name="research",
    workspace="inherit",
    model="pro",
)
log("Review:", review)
```

---

## Template C — Standalone macOS `WKWebView` CSS / Highlight Snapshot Harness

Use whenever debugging Safari/WKWebView rendering bugs (CSS Custom Highlights, `contenteditable`, selection, caret) — runs offscreen in ~3 seconds even if the Mac screen is locked.

```bash
swift - <<'SWIFT'
import AppKit
import WebKit

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

let webView = WKWebView(frame: NSRect(x: 0, y: 0, width: 700, height: 260))

class Del: NSObject, WKNavigationDelegate {
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let js = """
        (() => {
          // Mutate DOM / CSS.highlights here
          return 'ok';
        })()
        """
        webView.evaluateJavaScript(js) { res, err in
            print("JS:", res ?? "nil", err ?? "ok")
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
                webView.takeSnapshot(with: WKSnapshotConfiguration()) { img, _ in
                    if let img = img, let tiff = img.tiffRepresentation,
                       let rep = NSBitmapImageRep(data: tiff),
                       let png = rep.representation(using: .png, properties: [:]) {
                        try? png.write(to: URL(fileURLWithPath: "/tmp/wk_probe.png"))
                        print("SNAPSHOT_SAVED")
                    }
                    NSApp.terminate(nil)
                }
            }
        }
    }
}

let del = Del()
webView.navigationDelegate = del
webView.loadHTMLString("<!doctype html><html><body>Hello</body></html>", baseURL: nil)
app.run()
SWIFT
```

---

## Template D — `jodd-mcp` JSON-RPC Stdio Parity Probe

```bash
python3 - <<'PY'
import json, os, subprocess

proc = subprocess.Popen(
    [os.path.expanduser("~/.local/bin/jodd-mcp")],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
)
def send(obj):
    proc.stdin.write(json.dumps(obj) + "\n"); proc.stdin.flush()
def recv():
    return json.loads(proc.stdout.readline())

send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
    "protocolVersion": "2024-11-05", "capabilities": {},
    "clientInfo": {"name": "jodd-live-pass", "version": "1.0"},
}})
recv()
send({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})

send({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
    "name": "list_accounts", "arguments": {},
}})
print("ACCOUNTS:", recv()["result"]["content"][0]["text"])
proc.terminate()
PY
```
