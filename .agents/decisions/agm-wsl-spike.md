# Decision / Spike A0: `agm` 0.12.0 Windows + WSL (`Ubuntu-D`) Verification

Date: 2026-12-12
Repo: `D:\Project\agmag` (`agm` 0.11.4 → 0.12.0)

## Observed Facts (verified live on PowerShell + WSL `Ubuntu-D`)

1. **WSL paths & binaries (2a):**
   - `HOME=/home/<user>`
   - `agy`: `/snap/bin/agy` (installed via `snap`)
   - `agy` App Data: **`/home/<user>/snap/antigravity-cli/common/.gemini/antigravity-cli`** (`/home/<user>/.gemini/antigravity-cli` does **not** exist on this machine).
   - `codex`: `/home/<user>/.local/bin/codex`
   - `codex` sessions: `/home/<user>/.codex/sessions` (exists).
   - **Design consequence (A1/A2):** `Account::roots()` must support explicit `agy_dir` / `codex_dir` overrides and auto-probe `~/.gemini/antigravity-cli` with fallback to `~/snap/antigravity-cli/common/.gemini/antigravity-cli`.

2. **`\\wsl.localhost\Ubuntu-D` read latency from Windows (2b):**
   - `agy` brain (`8` items): **107 ms**
   - `codex` sessions (`76` files): **217 ms**
   - **Design consequence:** Direct UNC walk with `since_ms` mtime filtering is fast enough for `agm` scan without caching layers; `conversation_summaries.db` is still copied to a temp file before opening read-only to avoid SQLite locking issues over 9P.

3. **`agy --print /usage --output-format json` via `wsl.exe` (2c):**
   - Command: `wsl.exe -d Ubuntu-D --cd /tmp -- bash -lc 'timeout 20 agy --print /usage --output-format json'`
   - Result: **PASS** — clean JSON with `status: "SUCCESS"`, buckets `gemini-weekly`, `gemini-5h`, `3p-weekly`, `3p-5h`.

4. **`hc run --bg ... wsl.exe` & `WSLENV` (2e):**
   - `hc run --bg --json --name wsl-spike-test --cwd D:\Project\agmag -- wsl.exe -d Ubuntu-D -- bash -lc '...'`
   - Result:
     - `hc` spawns `wsl.exe` cleanly (`agent: "wsl.exe"`, `cwd: "D:\\Project\\agmag"`, `state: "live"` → `"finished"`, exit `0`).
     - Inside WSL, `PWD=/mnt/d/Project/agmag` and `which agm.exe` → `/mnt/c/Users/<user>/.cargo/bin/agm.exe` (interop works).
     - **CRITICAL FINDING:** Setting `$env:WSLENV` in the caller shell did **not** propagate `HC_TERMINAL_ID` into WSL (`TERM=` was empty) because `hc server` spawns child processes from the daemon's own environment, not the `hc run` client's shell.
   - **A4 decision, 2026-12-12** Use an internal agm wsl-exec helper launched by hc. Merge WSLENV in the child, then invoke wsl.exe directly with positional arguments. Never interpolate text into cmd.exe. See the [design](../../docs/superpowers/specs/2026-12-12-agm-0.12.0-windows-wsl-design.md).

5. **Additional micro-checks completed (2026-12-12):**
   - `codex app-server --stdio` over `wsl.exe`: `initialize` (`id:1`) returned clean JSON on **stdout** (`codexHome: "/home/<user>/.codex"`, `platformOs: "linux"`), while `codex` emits a `bubblewrap` warning on **stderr** (ignored because `codex_quota.rs` reads stdout only and keeps stdin open between `id:1` and `id:2`).
   - `hc run --help`: confirmed `hc run` has **no `--env` flag** (supports `--name`, `--cwd`, `--label`, `--bg`, `--outlive-parent`, etc.).
   - **Verification** A real hc probe through the helper preserved the terminal ID, account, working directory and literal arguments in Ubuntu-D.
