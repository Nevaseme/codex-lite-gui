# Windows Background for Codex Lite on Windows x64

Build the optional component from the root of the Lite checkout.

```powershell
.\windows-lite\Build.ps1 -WindowsBackground ..\windows-background-use\BackgroundUse.exe
```

This produces a separate `target/windows-lite-background` directory. The normal build retains its own output directory. Building just the component requires Python 3.10+, cargo and an existing Windows Background 1.46.0 installation matching the reviewed executable.

```powershell
python -X utf8 -B windows-lite/background/prepare.py ../windows-background-use/BackgroundUse.exe
```

The generator verifies the engine SHA-256 and checks four handshakes, the discovery response and the complete standard catalog. It compiles the result into the Rust executable. No tool result or user content is learned. The generated declarations and binaries stay outside Git. Run the generator before invoking Cargo directly in this crate.

Place `windows-background-lite.exe` next to `codex-session.exe` with an existing local `[mcp_servers.windows-background]` containing only `command` pointing at the absolute path of BackgroundUse.exe. The session broker passes process-local CLI overrides. It skips custom servers and profile selections. To opt out set `CODEX_LITE_ORIGINAL_BACKGROUND=1` before starting the broker or omit the optional executable. No change to the global config or official client is needed.

For a standalone stdio client pass `--server` and the absolute path of the existing engine. Alternatively place the executable beside the original host under the name `BackgroundUse.Lite.exe`. Never replace BackgroundUse.exe. The host and bundled driver must stay installed. A configured policy or different engine hash delegates the connection directly to the configured engine without native discovery or the extra tool.

## Operation

The reviewed engine's response to `server/discover` allows Codex CLI 0.179.0 to negotiate the standard handshake. Rust answers initialization, ping and tools/list directly. On first delegated call it starts the configured host, replays just the handshake, consumes its reply and forwards the request once. Sessions, window leases, approval exchanges, cancellation and all existing tools remain with the original host. The front end stays resident after handoff. This can cost time on the first general operation. The executable is held open against modification until handoff or disconnect during discovery.

`window_buttons` reads only native button-class captions for a single known numeric PID and window_id. It enumerates up to 2,048 descendants and returns up to 64 direct captions on a visible, non-minimized window. It checks the PID, window, session and interactive desktop before and after reading. No input, screenshot, background window activation, state cache or global permission is involved. It cannot distinguish every owner-drawn check box from a push button, read arbitrary accessibility labels, or prove a control is absent. Do not infer clickability or use it to work around denied access. Use the existing tools for full application state or actions.

## Legacy Windows Forms on scaled displays

0.2.1 supports an optional companion built from [the two-file source patch](windows-background-1.46.0.patch) against Windows Background 1.46.0. It uses the target application's client coordinates for capture and pointer messages. It uses ordinary client painting for WindowsForms10 windows. WPF and WinUI keep the composition path. The change is scoped to the Windows Background surface functions. The separate upstream driver's screenshot code is unaffected.

For a local rebuild, apply the patch once in the Windows Background checkout and use its build.ps1 with a new output directory. Review the resulting build before staging it under the name `BackgroundUse.Dpi.exe` beside the original `BackgroundUse.exe`. If the C# module ID changes, pass the reviewed SHA-256 via `prepare.py --dpi-sha256` and the original engine path. Generation requires that all four handshakes and complete original tool declarations match. No other runtime assets are replaced. A missing or different sibling falls back to the configured original server. Managed connections always launch the configured engine directly.

For `canvas_probe.py`, install Pillow in the test environment and use the Windows Background test checkout. Pass the full path of the standalone front end with `--binary`. The test uses an isolated non-input desktop. Optional `--capture` writes a synthetic PNG to a new path and inspects 12 additional frames without requesting a drag.

## Verification

`tests/background_contract.py` checks full catalog equivalence plus the single added tool, managed denial, large messages and handoff. `tests/background_probe.py` requires psutil and a Windows Background source checkout with its matching test helpers. It uses a temporary non-activating fixture. See [recorded results](../verification/7b3644f/README.md) for version and metric boundaries.
