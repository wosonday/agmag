# Changelog

## [Unreleased]

## [0.13.0] - 2026-12-28

### Thêm mới

- `[policy].disabled_quota_providers` (mặc định `[]`) cùng hai lệnh `agm quota disable <provider>` và `agm quota enable <provider>` (chỉ người dùng tương tác; hỗ trợ `codex`, `codex@<account>` và `opencode-go`). Khi tắt, mọi cửa sổ của provider được ẩn khỏi CLI, JSON, TUI, Board, MCP và chú thích quota nghỉ ở chu kỳ kế tiếp; daemon và `quota --refresh` bỏ qua nguồn đã tắt nhưng vẫn giữ quét phiên, chi phí, nhập mẫu thụ động từ log, cờ `quota_limited`, dữ liệu lịch sử và toàn bộ chính sách chặn ngân sách/xoay vòng.
- Ghi cấu hình bằng `toml_edit` theo cơ chế khóa tệp + ghi nguyên tử giữ nguyên chú thích, định dạng và CRLF; daemon, TUI và Board dùng chung `QuotaPolicyReloader` kiểm tra nội dung từng chu kỳ để áp dụng nóng danh sách tắt mà giữ bản hợp lệ gần nhất khi tệp đang sửa dở.
- Khi chuyển từ tắt sang bật bằng CLI, chỉ truy vấn một lần đúng nguồn vừa bật (kể cả khi chu kỳ poll bằng `0`, có thông báo lịch tự động đang tắt). Lỗi truy vấn vẫn giữ trạng thái đã bật, trả mã thoát 1, không tạo quota giả và không gọi `forget`.

## [0.12.0] - 2026-12-12

### Windows và WSL

- Một daemon Windows có thể theo dõi cả tài khoản mặc định `win` và các tài khoản WSL. Khai báo distro và công cụ theo [hướng dẫn cấu hình](README_vi.md#10-cấu-hình). Máy chỉ chạy Windows giữ nguyên cấu hình cũ.
- `agm spawn --account` và MCP `agm_spawn` chuyển đối số, thư mục làm việc và ID terminal sang WSL. Ghép phiên, hạn mức và ngân sách theo tài khoản.
- Khi chuyển phiên Codex, AGM kiểm tra ngân sách của tài khoản nguồn trước khi yêu cầu bàn giao và trước khi mở phiên kế nhiệm. Phiên WSL tiếp tục trong cùng distro và giữ phiên cũ nếu phiên mới lỗi.
- `agm ls`, `agm ps` và dashboard hiển thị tài khoản. `agm cost --by account` nhóm chi phí, `agm quota --account wsl` lọc hạn mức và `agm sys --check` chẩn đoán từng distro.
- Đường dẫn khai báo sẵn được ưu tiên khi không tìm thấy home. Khi thông báo ngân sách thất bại, daemon ghi lỗi và tiếp tục áp dụng chính sách.

### Nâng cấp

- Sao lưu `agm.db` và `providers.toml` khi AGM đã dừng. Lần mở đầu tiên chuyển schema v14 sang v15, thêm `sessions.account` mặc định `win` và chỉ mục tài khoản. Hướng dẫn khôi phục ở [mục 13](docs/AGM-0.4.0-GUIDE.md#13-agm-0120-trên-windows-và-wsl).
- API Rust `Roots::from_home()` trả `Result<Self>`. Bên gọi cần xử lý lỗi hoặc dùng `?`. OpenCode dùng SQLite nên khi đọc theo dòng sẽ trả `ParseError::UnsupportedSource`.

## [0.11.4] - 2026-12-10

### Thêm mới

- `agm quota forget <provider>`: xóa mọi dòng hạn mức của provider và các khóa `quota_limited:<provider>:*`, `quota_retired_warned:provider:<provider>:*` trong một savepoint; in `forgot quota provider <p> (<n> rows)`, `--json` trả `{"provider": p, "rows": n}`. Từ chối thoát 1 khi provider còn budget (`provider <p> still has budgets: <scopes>; remove them with agm budget rm <scope> first`) hoặc không có dữ liệu (`no quota data for provider <p>`). Chỉ CLI, từ chối run headless và terminal role `worker`.
- `[policy].quota_retire_days` (mặc định `14`, `0` = không bao giờ ẩn): cặp `(provider, cửa sổ)` có dòng mới nhất cũ hơn N ngày bị ẩn khỏi `agm quota`, TUI, board và MCP; `agm quota` thêm dòng `hidden (no data for more than N days): …`. Dữ liệu mới làm cặp hiện lại ngay. Mỗi tick, budget `provider:<p>:<w>` trỏ vào cặp đã ẩn mở một mục hộp thư `retired_budget`: không mở trùng khi mục cũ còn mở, và sau khi đóng chỉ mở lại khi có dòng mới hơn.

### Thay đổi

- Tiến trình con trên Windows chạy với `CREATE_NO_WINDOW`: mọi lệnh `git`, `hc`, `codex`, `opencode`, `agy` do `agm` và daemon nền (`--bg`) mở đều không tạo cửa sổ console mới. Đầu ra vẫn được đọc như trước; timeout gate vẫn kill cả cây tiến trình.
- `agy /usage`: bucket chỉ được nhận khi id là `gemini-<window>`, `3p-<window>` hoặc `gemini-argon-…-<window>`; id lạ (ví dụ `gemini-flash-weekly`) không còn bị gộp vào `agy-gemini`. Bucket lạ mở một mục hộp thư `agy_bucket` (mỗi id một lần) với câu `agy quota bucket "<id>" (window "<w>") is not recognised; agm ignores it until a release maps it`; `agm quota --refresh` liệt kê các id đã bỏ qua.

### Nâng cấp

- Công thức cho 0.11.4: `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`. Schema vẫn là v14.

## [0.11.3] - 2026-12-10

### Thêm mới

- `agm daemon restart [--timeout SECS] [--interval N]`: chạy đúng logic `stop` rồi khởi động lại daemon nền bằng tệp thực thi hiện tại với interval đã nhớ. Kết quả `Refused` thoát 1 và không khởi động gì; `Graceful`, `Forced` hay `NotRunning` in dòng stop rồi `agm daemon started (pid N, interval Ns, log <path>)`. Dùng khi đổi cấu hình; lệnh không thay binary đang cài.
- `[policy].provider_wait_max_min` (mặc định `0` = không hạn, hành vi cũ): khi bật, lượt chờ provider của rotation (`successor_blocked`), precheck `handoff_ready` và bước workflow `spawning` quá hạn thì chuyển `needs_attention` với lý do `provider blocked for more than N min: <reason>`. Đồng hồ chạy từ lần chặn đầu trong state/stage hiện tại, bị xóa mỗi lần đổi state/stage, và hết hạn chỉ xét khi provider vẫn chặn. Không kill hay interrupt phiên nguồn.

### Thay đổi

- `agm daemon --interval` thành tùy chọn. Thứ tự phân giải: `--interval` → `daemon.json` → `10`. Daemon ghi `daemon.json` (`{"interval": N}`) nguyên tử ngay sau khi lấy khóa, cả foreground lẫn `--bg`; `stop` và guard không xóa tệp. Tệp hỏng hoặc không đọc được in một cảnh báo và dùng 10. `--interval 0` bị từ chối, thoát 2 (`--interval must be >= 1`). `daemon.pid` thêm `interval` (pid file 0.11.2 thiếu trường này vẫn đọc được) và `agm daemon status` hiện interval.
- CSDL lên **schema v14**: `rotations.provider_wait_ms` và `task_runs.provider_wait_ms` (INTEGER, mặc định NULL). Bản 0.11.2 vẫn mở được CSDL v14 vì nó chấp nhận `user_version >= 13`.
- `check_restore_paths` đọc cả ba danh sách git ở dạng NUL-separated (`-z`), nên tên có khoảng trắng và ký tự ngoài ASCII không lọt qua kiểm tra. Restore bị từ chối khi tệp tracked bị xóa/đổi kiểu nằm dưới một symlink: `tracked path under a symlink at <parent>: <path>`. Runner không bao giờ chạy `git clean`.

### Nâng cấp

- Công thức: `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`. Interval nằm trong `daemon.json` nên sống qua lần nâng cấp.
- Trên Windows, `cargo install --path .` lỗi `os error 5` khi daemon còn chạy; `agm daemon stop` trước.

## [0.11.2] - 2026-12-09

### Thêm mới

- `agm mcp --skills a,b`: chỉ phục vụ đúng các skill được liệt kê trên mọi endpoint (`resources/list`, `skill://index.json`, `resources/read`, `prompts/list`, `prompts/get`); role bị hạn chế luôn có thêm `agm-worker-protocol`. Tên không có trong danh mục làm lệnh thoát 2; không có `--skills` thì hành vi giữ nguyên. Skill không được liệt kê trả lỗi y như skill không tồn tại (fail closed).
- `[workflow].max_brief_skills` (mặc định `3`, tối thiểu `1`): `validate_brief` từ chối dòng `skills:` có nhiều mục hơn giới hạn; `skills: none` và dòng rỗng tính là 0. Giới hạn áp dụng cả khi bật lẫn tắt `strict_brief`.
- `agm daemon --bg [--interval N]`, `agm daemon status` và `agm daemon stop [--timeout SECS]`: chạy daemon nền, xem trạng thái và dừng an toàn. Tệp trong `AGM_HOME`: `daemon.lock` (giữ suốt vòng đời daemon), `daemon.pid` JSON `{pid, start_time, started_ms, version}`, `daemon.stop` và `daemon.log` (stdout/stderr của `--bg`).
- `scripts/agm-run.sh` gọi `gate_summary` một lần trước khi bắt đầu `tasks`/`retake`; gate lỗi thì in thông báo và thoát 1, không tạo run record.

### Thay đổi

- Quy tắc bypass chỉ còn một câu: `Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them.` `docs_brief` không còn câu này; skill worker trỏ về gate và skill reviewer trỏ về brief thay vì chép lại danh sách class.
- `agm daemon stop` ghi `daemon.stop`; daemon kiểm tra ở mỗi ranh giới vòng lặp và trước mỗi lần ngủ, kết thúc tick hiện tại, xóa `daemon.pid` và `daemon.stop` rồi thoát 0. Hết `--timeout` (mặc định 30 giây) mà khóa vẫn bị giữ thì chỉ kill cây tiến trình khi `start_time` trong pid file khớp tiến trình đang sống và tên tệp thực thi là `agm`/`agm.exe`; ngược lại từ chối, thoát 1 và không kill gì. Gate đang chạy hành xử như sau Ctrl+C; engine workflow tự phục hồi ở lần khởi động sau.
- Chỉ một daemon: `--bg` lần thứ hai bị từ chối; `agm daemon` foreground khi daemon nền đang chạy cũng bị từ chối; `--replay` không lấy khóa. `stop` và `--bg` chỉ dành cho người dùng tương tác (từ chối run headless có `AGM_RUN_ID` và terminal role `worker`); `status` chỉ đọc, ai cũng dùng được.
- Gate lỗi sau khi gate đã commit hoặc làm bẩn cây: runner chạy `git reset -q --hard <runner-commit>` rồi `git reset -q --soft <head_before>` để model sau thấy đúng diff của worker; không bao giờ xóa tệp chưa track, và tệp bị gitignore không chặn restore cũng không bị xóa.

### Nâng cấp

- Công thức: `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`.
- Daemon 0.11.1 không có pid file và không giữ `daemon.lock`, nên 0.11.2 không thấy nó: dừng tay (Ctrl+C) trước khi cài 0.11.2.

## [0.11.1] - 2026-12-09

### Thêm mới

- `agm gate run --worktree WT --base REV --gates "CMD" [--shell sh|bash|pwsh|powershell|cmd] [--entry REPO/SLUG] [--task ID]`: gate cho lane thủ công. Lệnh yêu cầu worktree sạch và `--base` là tổ tiên của HEAD (có thể dùng chính HEAD). Guard kiểm tra lint-bypass trên diff và kiểm tra tiền tố commit khi bật quy tắc và có `--task`. Sau đó lệnh chạy các gate cách nhau bằng `;`. Mã thoát 0 khi đạt, 1 khi guard/gate lỗi, 2 khi điều kiện đầu vào sai. Có `--entry` thì lưu biên nhận lane cho HEAD (đạt hay lỗi đều ghi đè biên nhận cũ); không có `--entry` thì vẫn chạy guard và gate nhưng không lưu. Lệnh chỉ dành cho CLI. Lượt chạy headless (có `AGM_RUN_ID`) và terminal có vai trò `worker` đều bị từ chối.
- `[branches].require_lane_receipt` (mặc định `false`): khi bật, mục `ready` không có lượt workflow chưa huỷ cần biên nhận `agm gate run --entry` phủ HEAD; biên nhận của tổ tiên được chấp nhận nếu từ lúc gate đạt chỉ đổi tệp trong `.agents/`. Mục đã có lượt workflow giữ quy tắc biên nhận workflow, biên nhận lane bị bỏ qua.
- `scripts/agm-run.sh --entry REPO/SLUG` (hoặc `AGM_RUN_ENTRY`): lưu biên nhận lane cho lượt chạy; thiếu `--entry` thì không lưu biên nhận.

### Thay đổi

- `scripts/agm-run.sh` commit trước rồi chạy `agm gate run`, nên mọi commit của runner đều qua guard lint-bypass và gate; gate lỗi thì `reset --soft` về trạng thái trước commit để giữ lại diff và không giữ lại commit.
- Gate Node chọn package manager theo lockfile (`pnpm-lock.yaml` → `pnpm`, `yarn.lock` → `yarn`, còn lại `npm`); có `scripts.verify` thì chỉ chạy `verify`, nếu không bắt buộc `lint` và `test` (thiếu thì fail-closed nêu tên script) và chạy `typecheck` khi có. Không còn `--if-present`.
- Guard lint-bypass của workflow và `agm gate run` bảo vệ toàn bộ tệp `.mypy.ini` và `pyrightconfig.json`.
- Gate Python luôn chạy `ruff check .` và `ruff format --check .`; thêm `"$PY" -m mypy .` khi có `mypy.ini`, `.mypy.ini` hoặc `[tool.mypy]`, thêm `pyright` khi có `pyrightconfig.json` hoặc `[tool.pyright]`; test dùng pytest khi có marker pytest, nếu không dùng `"$PY" -m unittest discover -s tests` (hoặc không `-s tests` nếu không có thư mục `tests/`). `"$PY"` là `AGM_RUN_PYTHON`, rồi `python3`, rồi `python`.
- Gate Go dùng `test -z "$(gofmt -l .)"` thay cho `gofmt -l .`, vì lệnh cũ vẫn thoát 0 khi có tệp chưa định dạng.

### Nâng cấp

- CSDL lên schema v13, thêm bảng `lane_receipts` (khóa chính `entry`) lưu biên nhận gate của lane thủ công: task, worktree, HEAD/base, lệnh gate, dấu vân tay cấu hình, guard, mã thoát và thời điểm.

## [0.11.0] - 2026-12-09

### Thêm mới

- `[policy].block_on_stale_quota` (mặc định `false`): khi bật, budget provider có action `block` cũng chặn spawn template (`agm spawn`, bước workflow và kế nhiệm xoay vòng OpenCode) nếu số liệu hạn mức stale hoặc thiếu; không áp dụng cho phiên kế nhiệm Claude Code/Codex đã `manage`. Lý do chặn là chuỗi cố định, không có tuổi hay mốc thời gian, nên lượt workflow đang chờ không ghi lại `workflow_wait` mỗi tick. Muốn mở lại thì làm tươi hạn mức hoặc tắt khóa.
- `agm run ls` và `agm run show` in JSON khi đầu ra không phải terminal, đúng quy tắc chung của agm, kể cả không đưa `--json`. `run start|finish|cancel|prompt|check` vẫn in text trừ khi có `--json` để `scripts/agm-run.sh` đọc được.
- `agm ratchet report [DIR] [--threshold N] [--json]` gom tag `class:` trong `.agents/reviews/*.md`, đánh dấu class đạt ngưỡng hoặc có `severity: high|critical` là `[PUSHDOWN]`, phục vụ vòng lặp ratchet ở [VERIFICATION-LAYERS.md §3](docs/VERIFICATION-LAYERS.md#3-downward-ratchet-gardener-loop--memory-format). Lệnh chỉ đọc tệp, không mở CSDL và không cần Python; JSON khớp từng trường với `ratchet_report.py` của agent-tutorial.
- `scripts/agm-run.sh` tự chọn gate theo tệp đánh dấu ở gốc worktree (`Cargo.toml` → Rust, `pyproject.toml`/`setup.py`/`setup.cfg` → Python, `package.json` → Node, `go.mod` → Go), chạy gate của từng ngôn ngữ theo thứ tự và cộng số test của từng ngôn ngữ. Không có marker mà cũng không có `--gates` thì gate fail-closed, báo `pass --gates "CMD"`.

## [0.10.3] - 2026-12-09

### Sửa lỗi

- Workflow lưu ý định thu hồi reviewer trong `retire_pending` cùng lần chuyển bước và xử lý lại sau khi daemon khởi động lại. Chỉ dừng terminal OpenCode; reviewer Claude Code/Codex còn chạy được báo qua hộp thư `retire_manual` để người dùng xử lý.
- `ready` luôn cần gate tại HEAD hoặc diff chỉ trong `.agents/` kể từ `gate_sha`. Biên nhận ghi cả `gate_sha` (SHA thực sự chạy gate) và `head_sha` (HEAD hiện tại); khi khác nhau, ghi `gate_scope: .agents/-only diff`. Thiếu bằng chứng hoặc lỗi Git thì chạy lại gate.
- Khởi tạo xoay vòng kiểm tra và chèn trong cùng giao dịch SQLite `BEGIN IMMEDIATE`, tránh hai lượt đang hoạt động cho cùng terminal.
- `[policy].spawn_wait_max_min` mặc định `30`, tối thiểu `1`: spawn kế nhiệm bị chặn do tải máy quá hạn chuyển `needs_attention`, không kill/interrupt phiên nguồn. OpenCode tính từ lúc yêu cầu bàn giao cộng `handoff_timeout_min`; Claude/Codex tính từ mốc bàn giao. Chặn provider trước yêu cầu vẫn chờ, không có hạn này.

### Thêm mới

- `agm workflow resume <ID> --extra-round` cấp thêm đúng một vòng khi dừng vì hết vòng review; thiếu cờ thì từ chối, các lý do dừng khác vẫn tiếp tục không cần cờ.
- Xoay vòng còn `pending` vì agent bận quá `handoff_timeout_min` mở một cảnh báo hộp thư `waiting_idle` cho mỗi lượt, giữ nguyên trạng thái và không gửi, dừng hay sinh phiên.
- Mô hình TLA+ workflow/xoay vòng đã kiểm lại L1–L4 và R1–R5, kèm mutation kiểm độ nhạy trong [FINDINGS.md](docs/tla/FINDINGS.md). `needs_attention` là điểm dừng chờ người dùng; `cancelled` là kết quả kết thúc hợp lệ. Tiến triển xoay vòng giả định agent sẽ rảnh và chặn provider sẽ được gỡ.

### Nâng cấp

- CSDL tự migrate sang schema v12, thêm `retire_pending`, `gate_sha` (mặc định NULL) và `review_cap_extra` (mặc định `0`) vào `task_runs`.
- `[workflow].regate_after_docs` đã deprecated và không còn tác dụng từ 0.10.3; giữ khóa để cấu hình cũ vẫn nạp được. Quy tắc `gate_sha` luôn áp dụng, kể cả khi đặt `false`.

## [0.10.2] - 2026-12-08

### Sửa lỗi

- Khóa `BRANCHES.md` dùng khóa tệp HĐH tại `<thư mục chứa BRANCHES.md>/.agents/.runtime/locks/branches.lock`, thay khóa thư mục và đóng F1/F2/F3. Không có TTL hay thu hồi khóa: kernel nhả khóa khi tiến trình thoát hoặc chết; tiến trình tạm dừng vẫn giữ khóa. **Không bao giờ xóa tệp khóa**, kể cả sau khi nhả khóa. Thư mục khóa cũ được bỏ qua và giữ nguyên.
- Tệp tạm `BRANCHES.md.tmp-<pid>-<n>` có bộ đếm riêng cho mỗi lần ghi, tránh trùng tên giữa các luồng trong cùng tiến trình.

### Thêm mới

- Các mô hình TLA+: [khóa tệp](docs/tla/BranchesFileLock.tla), [vòng đời workflow](docs/tla/WorkflowLifecycle.tla) và [xoay vòng phiên](docs/tla/ManagedRotation.tla). [FINDINGS.md](docs/tla/FINDINGS.md) ghi kết quả và phản ví dụ; các phát hiện workflow/xoay vòng chỉ được tái hiện bằng test, chưa sửa hành vi sản phẩm.

### Nâng cấp

- Trước `cargo install`, dừng daemon, TUI, board và mọi `agm mcp`: agm 0.9/0.10.1 dùng khóa thư mục, không chặn lẫn với khóa tệp của 0.10.2.
- WSL và Windows không dùng chung khóa trên `/mnt/*`; không chạy cả hai để cập nhật cùng `BRANCHES.md` đồng thời.

## [0.10.1] - 2026-12-08

### Thêm mới

- `agm workflow submit` kiểm brief theo harness: `skills:` phải là một dòng CSV, `work_type: mechanical` cần `skills:` rỗng, `snc: S/N/C` cùng `touches_hotspot:` không được đòi tier cao hơn tier đã gửi, `phase:` phải hợp lệ. Các trường mới đều tùy chọn; `[workflow].strict_brief = true` (mặc định tắt) bắt buộc đủ 12 trường brief.
- `files_allowed:` trong brief được lưu vào CSDL lúc submit (schema v11). Gate từ chối diff chạm đường dẫn ngoài danh sách glob, trừ `.agents/`. Kiểm tra xét cả hai phía của đổi tên và sao chép, đường dẫn trích dẫn, symlink và submodule; mục diff không đọc được thì bị chặn.
- Mô hình TLA+ của khóa `BRANCHES.md` trong `docs/tla/`, kèm `FINDINGS.md` (F1 người giữ khóa quá hạn ghi đè, F2 hai người giữ khóa còn hạn, F3 lỗi `NotFound` khi ghi `owner`) và các test Rust `lock_cex_*` tái hiện từng phản ví dụ. Bản sửa khóa thuộc 0.10.2.

### Thay đổi

- Gate bảo vệ thêm `mypy.ini`, `pytest.ini`, `.flake8`, các mục `[mypy]`, `[mypy-*]`, `[tool:pytest]`, `[flake8]` trong `setup.cfg` và `[pytest]`, `[flake8]`, `[testenv*]` trong `tox.ini`. `[DEFAULT]`, phần trước tiêu đề đầu tiên và mục có dòng mơ hồ cũng được bảo vệ; ký tự xuống dòng mà Python nhận nhưng agm không tách thì coi là không đọc được.
- `package.json` có `"scripts"` trùng sẵn từ trước không còn bị chặn khi các script được bảo vệ không đổi.
- Dấu vân tay cấu hình trong biên nhận dùng tiền tố độ dài cho mỗi trường; giá trị băm khác 0.10.0.
- `GitCli::diff_since` ép `--submodule=short --ignore-submodules=none` để cấu hình git của repo không đổi được định dạng diff.
- Ba skill built-in cập nhật cho guard nhiều ngôn ngữ, `files_allowed`, tag `class: scope` và biên nhận kiểm toán.

## [0.10.0] - 2026-12-08

### Thêm mới

- Gate chặn thay đổi các tệp cấu hình ESLint, TypeScript, Ruff, Clippy, rustfmt và GitHub Actions được bảo vệ. Với `pyproject.toml`, `Cargo.toml` và `package.json`, gate so sánh các mục lint và script được bảo vệ để vẫn cho phép cập nhật phiên bản và dependency ở các mục khác.
- Gate bảo vệ `.agents/memory/published/` và `.ua/`. Bật `[workflow].require_commit_prefix` để yêu cầu tiền tố `<ID task>:` trên tiêu đề commit. Mặc định tắt. Quy tắc này chạy khi bật `block_lint_bypass` và miễn cho commit chỉ sửa tệp trong `.agents/`.
- Khi gate đạt, agm lưu biên nhận vào CSDL kèm SHA và dấu vân tay cấu hình, rồi xuất bản sao JSON ra `.agents/.runtime/audit/<ID>.json` trong repo chính. Với mục gắn với workflow, guard `ready` yêu cầu biên nhận khớp HEAD hoặc một tổ tiên chỉ có thay đổi trong `.agents/` kể từ lần gate đạt. Biên nhận chỉ cấp khi worktree sạch sau gate và ghi rõ guard có chạy hay không; lỗi ghi bản sao JSON chỉ cảnh báo, không làm gate thất bại. CSDL lên schema v10 (bảng `audit_receipts`).

### Thay đổi

- Kiểm tra chỉ thị bỏ qua lint mở rộng sang Python (`noqa`, `type: ignore`, `pyright: ignore`) và Rust (`allow`, `expect`, kể cả qua `cfg_attr`).
- Tệp review đã commit cần dòng `verdict: PASS` hoặc `verdict: ĐẠT` để đặt `ready`. agm từ chối verdict PASS có Blocker hoặc tag `class:` ngoài tập cho phép, đồng thời đối chiếu đường dẫn và SHA với bản ghi review của workflow nếu có. Đặt `[branches].require_verdict = false` để tắt các kiểm tra verdict và đối chiếu review này.
- `[workflow].max_review_rounds` giảm mặc định từ 3 xuống 2. Lượt chạy chuyển sang `needs_attention` sau hai review CHƯA ĐẠT theo mặc định.

## [0.9.0] - 2026-12-01

### Thêm mới

- `agm tui`: thanh tab được trang trí: mỗi tab có biểu tượng (`⌂ ◔ ∑ ▣ $ ✉ ⚙ ⇄ ≡`), đệm 1 ô hai bên và nằm sát nhau (không hiện số phím tắt; phím `1`–`9` vẫn chuyển tab); số đếm trên tab Terminals (agent đang chạy), Inbox (mục đang mở, đỏ đậm khi có mục chờ người dùng trả lời) và Workflows (lượt chưa kết thúc); tab sáng lên và gạch chân khi rê chuột. Cửa sổ hẹp thì rút gọn tên, rồi chỉ còn biểu tượng. `AGM_ASCII=1` không có biểu tượng.
- Bản ghi lượt chạy headless (`opencode run`, `codex exec`, `copilot -p`): `agm run start|finish|ls|show|prompt|cancel|check`, bảng `headless_runs` (schema CSDL v9) lưu tool, model, worktree, plan, task, terminal cha, toàn bộ prompt, trạng thái, mã thoát, commit và số test trước/sau. `agm run start --retake-of <id> [--note …]` giao lại một yêu cầu (kèm câu trả lời của người dùng); `agm run cancel --batch` dừng loạt chạy trước thợ kế tiếp.
- Danh tính lượt chạy: khi có `AGM_RUN_ID`, `agm send` (CLI và MCP) ghi người gửi là `run:<id>`; đích `parent` trỏ về terminal điều phối. Tin từ/tới lượt chạy chỉ được ghi lại, không bao giờ gõ vào terminal nào; chỉ `QUESTION`/`BLOCKED` gửi `user` mới vào hộp thư.
- Kết quả có thẩm quyền do runner ghi: `REPORT` khi commit (sha, số test trước→sau), `ERROR` khi gate fail (đuôi log), `BLOCKED` "STOP" vào hộp thư khi mọi model đều thất bại.
- Script `scripts/agm-run.sh` (`one`, `tasks`, `retake`) thay runner tạm: chạy từng task của plan qua chuỗi model, gate fmt/clippy/test, yêu cầu số `#[test]` tăng, commit, và báo mọi bước vào agm.
- `agm tui`: ẩn tin cũ hơn `[tui].messages_max_age_h` (mặc định 72, `0` = không ẩn) với một dòng thông báo; phím `a` trên panel Messages hoặc lệnh `msgs [all|recent]` để xem lại. `--plain` cũng ẩn tin cũ.
- `agm tui`: phần Workflows liệt kê các lượt chạy headless (đang chạy và kết thúc trong 24 giờ); lệnh `run [<id>]` hiện chi tiết.
- `agm messages prune --older-than <N>d` (tối thiểu 24h, `--dry-run` để xem trước): chỉ người dùng ở terminal tương tác, luôn hỏi y/N; giữ mục hộp thư còn mở và tin của lượt chạy/workflow đang hoạt động; chỉ mục FTS luôn khớt.

### Thay đổi

- Loại tin lưu trong CSDL chuyển hẳn sang tiếng Anh: `ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL`. Migration v9 đổi tin và mục hộp thư cũ; mã tiếng Việt (`GIAO`, `BÁO CÁO`, …) vẫn được nhận khi nhập và khi đọc. Brief của workflow, kỹ năng built-in và tài liệu harness dùng mã tiếng Anh.
- Lượt chạy headless (`AGM_RUN_ID`) chỉ được dùng các lệnh đọc và `agm send`; không bao giờ kill/interrupt, spawn, duyệt, dọn dẹp hay xóa tin; MCP của lượt chạy luôn ở vai `worker`.
- Bản agm cũ hơn 0.9.0 từ chối `providers.toml` có bảng `[tui]`.

### Sửa lỗi

- `agm send --type REPORT` (và các mã tiếng Anh khác) từ CLI không còn bị từ chối; trước đây chỉ MCP và TUI nhận mã tiếng Anh.

## [0.8.2] - 2026-12-01

### Thêm mới

- `agm tui`: thanh tab trên cùng (`Overview` + một tab cho mỗi phần: Quota, Usage, Terminals, Budgets, Inbox, System, Workflows, Messages). Bấm chuột vào tab, phím `[`/`]` (khi đang chọn một panel hoặc dòng lệnh trống), `1`–`9` (khi đang chọn một panel), `Esc` để về Overview, hoặc lệnh `tab <tên>` (chấp nhận tiền tố và số). Overview giữ nguyên; các tab khác hiển thị một phần trên toàn màn hình. `view …` vẫn chọn các phần của Overview và chuyển về Overview.
- `agm tui`: một dòng trạng thái máy ở bên phải thanh tab (`● OK  cpu 23%  ram 61%  C: 78%`, cùng ngưỡng 60/85% với `--plain`), tự rút gọn khi cửa sổ hẹp; bấm vào để mở tab System.
- Bảng Terminals có cột `dir` (thư mục làm việc; thư mục home hiện là `~`, đường dài được rút gọn từ bên trái); tab Terminals hiện đường dẫn dài hơn.
- Lệnh `mouse` trong `agm tui` (cả thanh `:` của board): bật lại chuột và hiện trạng thái (chế độ console, số lần tự khôi phục); `mouse off` / `mouse on`.

### Sửa lỗi

- Chuột trong `agm tui` và `agm board` không còn mất giữa chừng (bấm chuột thành bôi đen chữ như khi giữ Shift): tiến trình con không còn dùng chung stdin của console (`opencode api GET /api/model`), và ứng dụng tự kiểm tra rồi khôi phục chế độ console (raw mode + chuột) sau mỗi lần làm mới, sau lệnh, khi đổi kích thước cửa sổ và khi chuyển màn hình.

## [0.8.1] - 2026-12-01

### Thêm mới

- `agm workflow submit` (CLI và MCP `agm_workflow_submit`) kiểm tra `skills:` và `skill_refs:` trong task file: tên kỹ năng phải có trong `agm skills ls`, đường dẫn `SKILL.md` phải tồn tại (tuyệt đối hoặc tương đối với repo), URI `skill://<tên>/…` phải trỏ tới kỹ năng có trong danh mục. Giá trị bắt đầu bằng `none` được bỏ qua; ID của nền tảng khác (ví dụ `superpowers:tdd`) không bị kiểm. Sai thì từ chối trước khi tạo worktree hay ghi DB.

## [0.8.0] - 2026-12-01

### Thêm mới

- Gate shell chọn được: `[workflow].gate_shell` (`cmd`, `pwsh`, `powershell`, `sh`, `bash`; bỏ trống = shell nền tảng) và `agm workflow submit --gate-shell`; agent không bao giờ chọn được shell (chỉ người dùng), và trên Windows `sh`/`bash` không bao giờ trỏ vào launcher WSL trong `%SystemRoot%`.
- Bản ghi review: reviewer ghi `.agents/reviews/<ID>-<n>.md` và commit riêng tệp đó; commit chỉ chạm `.agents/` không còn kích hoạt một lượt gate mới.
- Chạy lại gate sau bước docs: `[workflow].regate_after_docs` (mặc định bật) chạy lại gate khi HEAD đã đổi sau docs; gate fail chuyển `needs_attention`, không nâng tier và không sinh thêm thợ.
- Tự cập nhật `BRANCHES.md` khi lượt chạy `ready`: `[workflow].update_branches` (mặc định tắt), `agm workflow submit --branch-entry REPO/SLUG` và `branch_entry` của `agm_workflow_submit`, đi qua đúng guard review 0.4.1; guard từ chối thì mở hộp thư kèm lệnh `agm branch set` thủ công và lượt chạy vẫn `ready`.
- Tự tiếp tục lượt chạy `paused`: `[workflow].auto_resume = "answered"` (mặc định `"off"`) chỉ resume khi thợ đã trả lời (tin nhắn hoặc `reply` thành công); `needs_attention` không bao giờ tự resume.
- Schema CSDL v7/v8: cột mới cho `task_runs` và chỉ mục FTS5 trigram cho `agm log --grep` (mẫu 3 ký tự trở lên, không phân biệt hoa thường theo Unicode; mẫu ngắn hơn vẫn dùng `LIKE` như trước).
- Giải mã percent-encoding trong URI `skill://`: `%XX` được giải mã rồi kiểm lại từng đoạn trước khi chạm hệ tệp (`50%25.md` đọc được tệp `50%.md`).
- Kỹ năng vận hành built-in `agm-worker-protocol`, `agm-reviewer-protocol`, `agm-branch-ready-protocol`: `[skills].builtin` (mặc định bật), phục vụ qua `skill://` và MCP prompts; `agm skills resolve` ghi chúng vào `AGM_HOME/skills/builtin-0.8.0`.
- MCP `prompts`: `prompts/list` liệt kê một prompt cho mỗi kỹ năng (kể cả built-in) và `prompts/get` trả nội dung `SKILL.md`, có tham số tùy chọn `request`.

### Thay đổi

- Xoay vòng phiên Claude/Codex đã `manage` đứng yên chờ khi provider của phiên kế nhiệm bị budget `block` vượt ngưỡng cứng (ghi `rotation_wait`, không gửi yêu cầu bàn giao); không dừng hay ngắt phiên nào.
- Dừng cây tiến trình trên Linux dùng pidfd: mở pidfd trước khi kiểm danh tính rồi mới gửi tín hiệu, nên PID bị tái sử dụng không bao giờ bị dừng nhầm; lỗi `pidfd_open` khác `ESRCH` thì không gửi tín hiệu.

### Sửa lỗi

- Bộ test chạy được trên Linux (CI `ubuntu-latest`): chuẩn hóa đường dẫn Unix trong `correlate` (bỏ `/` cuối, giữ đường dẫn có ổ đĩa kiểu Windows), các test dùng giả định của Windows có thêm nhánh Unix.
- Đọc hạn mức Codex tự dừng tiến trình `codex app-server` do chính nó mở nếu tiến trình treo quá hạn (chỉ sau khi kiểm danh tính chính xác); mọi phiên Codex/Claude khác vẫn được bảo vệ.

## [0.7.0] - 2026-11-30

### Thêm mới

- Skills over MCP: thêm capability `resources` (`subscribe: false`, `listChanged: false`); `resources/list` liệt kê danh mục kỹ năng (bắt đầu bằng `skill://index.json`), `resources/read` đọc `skill://<name>/SKILL.md`, `skill://<name>/references/<file>` và `skill://index.json`; mọi đường dẫn có `..` hoặc ký tự lạ đều bị từ chối (`-32602`). Thêm `[skills] paths = [...]` (quét một cấp, cùng tên thì bản đầu tiên thắng) và lệnh `agm skills ls|resolve` để lấy danh sách/đường dẫn `SKILL.md` cho phiên không mount MCP.
- MCP lọc theo vai trò: `agm mcp --role R` kết hợp với vai trò của terminal trong `agm.db`, **chọn cái bị hạn chế nhất** (`--role` không bao giờ mở rộng quyền). Vai trò `worker`/`explore`/`auditor`/`audit` chỉ thấy và gọi được `agm_send`, `agm_quota`, `agm_branch_get` cùng toàn bộ `resources/*`; mọi tool khác (kể cả `agm_spawn`, `agm_branch_update`, `agm_workflow_submit`) bị ẩn và từ chối không có tác dụng phụ, chỉ ghi action `mcp_denied`.
- `agm tui`: thêm bảng `workflows` chọn qua `view workflows` (nằm trong số tối đa 3 bảng), hiện lượt chạy với đầu việc, tier, số lần thử, trạng thái và terminal; render sạch ở 110 cột (chế độ chữ cũng gọn ở 60 cột).
- `agm budget set provider:<name>:<minutes> --soft S --hard H --action block`: vượt ngưỡng cứng thì từ chối spawn các template ánh xạ tới provider đó. Ánh xạ nằm ở `[templates."<name>"] provider = "<provider>"` trong `providers.toml`; dữ liệu hạn mức cũ/stale thì không chặn.

### Thay đổi

- `actions::spawn_precheck` giờ cũng từ chối template của provider đang bị block, nên CLI, MCP, xoay vòng và engine workflow đều đi qua một chỗ kiểm (workflow đứng yên chờ thay vì chuyển `needs_attention`).

## [0.6.1] - 2026-11-30

### Thêm mới

- `agm sys --check [--samples N]`: kiểm sức khỏe máy trước khi spawn; in `ok` / `ok (warn: …)` / `busy: …`, thoát mã **0** (kể cả có cảnh báo) hoặc **7** khi RAM/đĩa vượt ngưỡng; `--json` trả `status`, `busy`, `warnings`, `ram_pct`, `cpu_avg_pct`, `cpu_samples`, `--samples N` đổi số lần đo CPU trong một lần gọi. CPU là trung bình của N lần cách nhau `spawn_cpu_interval_ms`, **chỉ cảnh báo, không bao giờ chặn**. Cấu hình mới trong `[policy]`: `spawn_max_ram_pct` (mặc định 95%), `spawn_warn_cpu_pct` (95%), `spawn_cpu_samples` (5, giới hạn 1–30), `spawn_cpu_interval_ms` (1000 ms, không nhỏ hơn chu kỳ tối thiểu của sysinfo), `spawn_min_free_disk_gb` (mặc định `None` = tắt); `None` ở một ngưỡng thì tắt ngưỡng đó.
- Spawn (CLI, MCP, workflow và xoay vòng) giờ hỏi cùng một verdict trước khi mở terminal: RAM/đĩa quá ngưỡng → từ chối, ghi action `spawn_busy`; CPU cao chỉ ghi `spawn_cpu_warn`, vẫn spawn. Chỉ người dùng ở TTY mới dùng được `agm spawn --ignore-health` để bỏ qua RAM/đĩa — agent không bao giờ bypass được. Lượt workflow đang `queued`/`spawning` khi gặp Busy thì đứng yên, ghi `resource_wait` một lần cho mỗi episode rồi thử lại ở tick sau, không fail hay đổi tier.

### Sửa lỗi

- Dừng cây tiến trình an toàn bằng `sysinfo`, thay ba chỗ gọi `taskkill /T /F` (quota Codex, quota OpenCode, danh sách model OpenCode). Trước khi dừng, agm kiểm từng node: nếu có Claude Code hoặc Codex trong cây thì từ chối toàn bộ; kiểm cả `start_time` để không dừng nhầm PID đã tái sử dụng.
- Gate workflow khi hết hạn giờ dừng cả cây tiến trình thay vì chỉ tiến trình con trực tiếp: `cargo`/`rustc` cháu không còn giữ khóa `target/`; tiến trình còn sống sau khi dừng được ghi vào lý do lỗi của gate.

## [0.6.0] - 2026-11-30

### Thêm mới

- `agm workflow submit|ls|show|resume|cancel`: engine chạy trong `agm daemon`, lưu bản ghi `task_runs` và chuyển trạng thái `queued`/`spawning`/`working`/`reviewing`/`docs_updating` tới `ready`, `paused` hoặc `needs_attention`; gate token 0 và chặn `eslint-disable` trước khi tốn token hay sinh reviewer, tự nâng tier sau 2 lần gate fail, spawn an toàn sau khi daemon khởi động lại, tạm dừng/tiếp tục và cấu hình `[workflow]`.
- MCP: thêm `agm_workflow_submit` và `agm_workflow_status` (10 tool; terminal vai trò `worker` bị từ chối submit).
- `agm log --grep TEXT [--task ID] [--kind KIND] [--limit N] [--json]`: tìm kiếm nhanh qua actions, tin nhắn và lỗi workflow; giữ nguyên `agm log <SESSION> [--limit N] [--full]`.
- Schema CSDL v6 với bảng `task_runs` (migration từ v5 từng bước, không mất dữ liệu cũ).
- Bảng dự án TUI: bắt chuột (nhấn để chọn/focus, cuộn, nhấp đúp mở hoặc soạn trả lời inbox), giữ Shift+kéo để chọn chữ; `AGM_MOUSE=0` để tắt.
- Màn tổng `agm tui`: chuột nhấn để chọn/focus, cuộn để đổi lựa chọn hoặc cuộn panel, nhấp đúp mở bảng dự án của terminal hoặc điền sẵn `reply <id> `; kéo viền để đổi tỉ lệ panel (lưu `tui_layout`), nhấp đúp viền hoặc `layout reset` để trả lại tỉ lệ tự động; `?` hiện trợ giúp.

### Thay đổi

- Màn tổng của `agm tui` giờ tự chia chiều cao các panel theo nội dung (Inbox trống chỉ cao 3 dòng, Messages nhận phần diện tích còn lại thay vì cố định 8 dòng); bảng Terminals gọn hơn với tiêu đề `Terminals (N agents · M shells)`: ẩn cột toàn dấu `-`, xếp agent trước, shell thường sau và làm mờ shell.

## [0.5.0] - 2026-11-24

### Thêm mới

- Ủy quyền runtime: `agm approval check <action> [--lane <L>] [--task <T>]` và tool MCP `agm_approval_check` (8 tool) kiểm theo whitelist `[policy].delegated_actions` hoặc grant còn hiệu lực, in JSON và thoát **0** allowed / **5** requires_human / **6** hard-prohibited; `approval add` từ chối lane/task/action rỗng và hành động hard-prohibited, `Policy::validate` từ chối `delegated_actions` rỗng hoặc hard-prohibited.
- TUI: thêm chế độ xem theo dự án (`cd`/`cd <tên>`/`cd ..`, `show <#>`), hiển thị cây agent (trạng thái, hoạt động gần nhất, thanh ngữ cảnh, sparkline token 60 phút, giai đoạn nhánh), hộp thư và tin nhắn lọc theo dự án; `reply`/`done`/`send` vẫn dùng `#ID` toàn cục.
- Bảng dự án toàn màn hình (ratatui): `agm board [dự án]`, và `cd <dự án>` trong `agm tui` (thoát bằng `q` để về `agm>`; bản chữ cũ là `cd -t <dự án>`). Ba cột: dự án + trạng thái | cây điều phối với đường nối cha → con ghi loại và tuổi tin gần nhất (sáng khi dưới 5 phút) | chi tiết agent (giai đoạn nhánh, ngữ cảnh, sparkline token) + hội thoại của agent; hộp thư ở dưới. Phím: `tab`, `↑↓←→`/`hjkl`, `⏎`, `r` trả lời, `d` xong (xác nhận `y`), `s` gửi, `/` lọc, `p` chọn dự án, `t` đổi theme (Catppuccin Mocha, Tokyo Night, Nord; lưu lại), `?`, `q`. Khổ < 120 cột bỏ cột dự án, < 80 cột hiện danh sách một dòng mỗi agent; `AGM_ASCII=1` dùng viền ASCII. Không có kill/interrupt/cleanup trong bảng; chỉ người dùng ở TTY mở được.
- `agm tui` giờ là app toàn màn hình (ratatui): màn tổng với Quota (thanh % còn lại theo màu), Terminals và Inbox (bảng chọn dòng), Messages (ghim dưới), Usage/Budgets/System (giữ chữ màu cũ trong panel), thanh lệnh `agm>` có lịch sử (`↑↓`), panel Output cho `show`/`cd`/`cleanup`; `kill`/`interrupt`/`cleanup` xác nhận bằng popup gõ `y` rồi `⏎`. `cd <dự án>` hoặc `⏎` trên một terminal mở bảng dự án ngay trong app, `q` quay về màn tổng, `ctrl+c` thoát. Phím trong panel: `tab`, `↑↓`, `⏎`, `r`/`d` (inbox, điền sẵn lệnh), `s` (terminal), `t` theme, `PgUp`/`PgDn` cuộn Output. Giao diện dòng lệnh cũ: `agm tui --plain`. Hai giao diện chạy lệnh qua cùng một bộ xử lý nên giữ nguyên ý nghĩa và câu báo.
- Bảng dự án: mọi CEO luôn ở hàng đầu, mỗi CEO một khối cột chứa thợ của mình (thợ mất cha vào khối `no CEO`; khối xếp chồng khi hẹp, báo `↓ N more` khi không đủ chỗ); thẻ 4 dòng căn giữa (tên, model, doing, ‹task›) với màu theo vai trò; cột trái chỉ còn Status (mỗi trạng thái một dòng); trong `agm tui` bảng có thanh lệnh `agm>` (`:` để gõ). Màn tổng: Quota vừa nội dung, Terminals rộng hơn với tiêu đề gọn.

### Thay đổi

- Danh sách dự án trong `cd` (không đối số) và cột dự án của `agm board` giờ ẩn các dự án idle (không còn agent live và không có inbox mở); dòng `N idle project(s) hidden — cd <name> still opens them` cho biết số dự án bị ẩn, nhưng `cd <name>` vẫn mở được chúng. Dự án đang hiển thị trên bảng không bị ẩn.
- Ngưỡng ngữ cảnh riêng cho Claude Code và Codex: `[policy].interactive_ctx_warn` (mặc định 40) và `[policy].interactive_ctx_rotate` (mặc định 50). Cảnh báo ngữ cảnh, xoay vòng phiên đã `agm manage`, cảnh báo phiên chưa quản lý và việc hủy vòng tự động khi ngữ cảnh giảm đều dùng cặp này cho `claude-code`/`codex`; thợ OpenCode và app khác vẫn dùng `ctx_warn`/`ctx_rotate` (50/70).

### Sửa lỗi

- `agm cleanup` dọn được phiên Claude/Codex đã bàn giao: khi mở terminal, agm ghi `created_ms` thật của herdr (`hc get`) thay vì giờ của tick, và daemon sửa lại các hàng đã ghi lệch (cùng address/app/cwd, do agm mở, lệch dương tối đa 60 giây; mỗi lần sửa ghi action `resync_created_ms`). Trước đây mọi lần xoay phiên có quản lý đều bị cleanup bỏ qua vì `created_ms` lệch vài trăm mili-giây.
- `agm tui` không còn chặn người dùng trong pane shell của herdr khi cờ reported hoặc app agent trong agm.db còn sót lại từ một agent đã thoát.

## [0.4.1] - 2026-11-23

### Thay đổi

- `agm branch set ... status=ready` (và `agm_branch_update`) đòi bằng chứng review: `review=.agents/reviews/<tệp>.md@<sha>` ở token đầu (phía sau được ghi chú tự do). Tệp review phải đã commit ở HEAD của `--worktree`, nhắc 7 ký tự đầu của `<sha>`, và từ `<sha>` tới HEAD không đổi tệp nào ngoài `.agents/`. Đổi `review` của mục đã `ready` cũng chạy lại guard. Guard không đọc verdict và không kiểm Audit. **Không tương thích ngược:** lệnh `status=ready` thiếu bằng chứng giờ bị từ chối.

### Sửa lỗi

- `agm spawn` (đường dự phòng `cannot start "sh"` trên Windows): khi terminal đã mở mà không gửi được brief template, không còn báo thành công. CLI vẫn in địa chỉ nhưng thoát mã **3** (brief nằm trong hộp thư `brief_failed`); `agm_spawn` qua MCP trả lỗi; xoay vòng chuyển `needs_attention`, ghi `new_terminal` và không còn bảo `agm spawn` lại (tránh sinh trùng thợ).

## [0.4.0] - 2026-11-22

### Thêm mới

- `agm mcp`: MCP server qua stdio (JSON-RPC 2.0, mỗi dòng một thông điệp; giao thức 2025-06-18 / 2025-03-26 / 2024-11-05) với 7 tool: `agm_send`, `agm_inbox`, `agm_ps`, `agm_quota`, `agm_spawn`, `agm_branch_get`, `agm_branch_update`. Không có tool kill/interrupt/manage/cleanup/reply/done. Người gửi là `HC_TERMINAL_ID` của bên gọi hoặc `agent`, không bao giờ `user`; đối số lạ bị từ chối; `agm_quota` chỉ đọc DB do `agm daemon` giữ mới.
- `agm branch get|set`: đọc/ghi mục `### <lane>/<slug>` trong `BRANCHES.md` dưới khóa `<thư mục BRANCHES.md>/.agents/.runtime/locks/branches` (cùng đường dẫn với khóa `mkdir` tay cũ; thu hồi khi cũ hơn 60 s, chờ tối đa 30 s), ghi bằng tệp tạm + đổi tên. Kiểm trạng thái và khóa hợp lệ; `status: ready` cần `head` hex 12–40 ký tự, `--worktree` sạch và HEAD khớp; terminal vai trò `worker` bị từ chối.

### Sửa lỗi

- `agm branch`: lệnh git kiểm `ready` chạy trước khi lấy khóa (git chậm không còn làm khóa bị thu hồi giữa chừng); kiểm `ready` cả khi đổi `head` của mục đã `ready`; khóa ghi mã chủ (`owner`) nên không xóa nhầm khóa của tiến trình khác và không cướp khóa vừa được tạo lại; đổi tên tệp thử lại khi Windows báo bận (Defender/indexer: mã 5, 32, 33); bỏ qua BOM UTF-8 và chú thích sau tiêu đề mục.
- Mở CSDL mới tinh từ nhiều tiến trình cùng lúc (nhiều phiên `agm mcp`) không còn lỗi "database is locked".
- `--role` được chuẩn hóa (bỏ khoảng trắng, chữ thường), nên `Worker`/`worker ` vẫn tính vào `max_workers`; role rỗng bị từ chối.
- `agm reply` trên mục do MCP gửi mà không rõ terminal: báo rõ không có terminal để trả lời (dùng `agm done`).

## [0.3.3] - 2026-11-21

### Thêm mới

- `agm done`: đóng hàng loạt mục hộp thư theo ID/khoảng/danh sách (`N`, `N-M`, `N,M-K`) và bộ lọc `--kind`/`--terminal`/`--source` (AND); bỏ qua mục `blocked` trừ khi chỉ định `--source blocked` hoặc đúng một ID đơn; TUI hỗ trợ `done`/`d` với cú pháp tương tự (`kind:K`, `term:T`).

### Sửa lỗi

- `agm manage` / xoay vòng Claude/Codex dùng nhầm thư mục gốc của shell khi người dùng đã `cd` sang dự án khác: `agm manage` lấy **thư mục hiệu lực** (`foreground.cwd` của hc nếu có, ngược lại `cwd` gốc) cho `launch_spec.cwd`; `agm rotate` ghi `rotations.cwd` theo `launch_spec.cwd` (thư mục người dùng đã xác nhận), nên tệp bàn giao và phiên kế nhiệm ở đúng dự án. Terminal do hc sinh (OpenCode) không có `launch_spec` giữ nguyên hành vi cũ.
- `agm hook install` chạy lại không còn báo lỗi khi statusLine hiện có đã là của agm (`… hook statusline`): in "already installed" và thoát 0. statusLine của script khác vẫn không bao giờ bị ghi đè.

## [0.3.2] - 2026-11-21

### Thay đổi

- `agm cost`: hàng **SUM** được tách khỏi các dòng dữ liệu bằng vạch kẻ đôi (như vạch dưới tiêu đề) cho dễ nhìn.
- Help CLI (`agm --help` và help của mọi lệnh, lệnh con) chuyển sang tiếng Anh; mã tin nhắn (`GIAO`, `BÁO CÁO`…) giữ nguyên, kèm giải nghĩa và alias tiếng Anh. Sửa mô tả `rotate --yes` cho đúng hành vi (không có lời nhắc nào để bỏ qua).

### Sửa lỗi

- `agm sys` (Windows): mount không có `\` ở cuối (vd thư mục mount) vẫn nhận đúng định danh volume, thay vì coi là không rõ; thêm test khóa việc định danh volume không bao giờ lọt vào JSON.

## [0.3.1] - 2026-11-20

### Thêm mới

- **Theo dõi tài nguyên máy** `agm sys`: CPU % kèm tải **từng nhân** (lưới trong `agm sys`, một dòng biểu đồ cột trong TUI; JSON `per_core_percent`), RAM/swap, từng ổ đĩa (dung lượng đã dùng/còn trống, tốc độ đọc/ghi) và phần RAM/CPU do **cây tiến trình** của từng agent chiếm (`claude-code`, `codex`, `opencode`, `agy`, app desktop tách riêng `*-app`), hàng **Σ SUM**; báo cáo có màu, biểu tượng, thanh tỉ lệ RAM theo màu từng agent và dòng đánh giá tải `OK / BUSY / HIGH LOAD` (cảnh báo ổ đầy từ 90%); `--json` cho agent, `NO_COLOR=1` để in không màu. Số liệu đo trực tiếp (crate `sysinfo`), không ghi vào CSDL. `agm tui`: thanh tiêu đề luôn có `cpu · ram · ổ đầy nhất` tô màu theo tải; bảng mới `system` chọn qua `view`.

### Sửa lỗi

- `agm sys`: gộp ổ đĩa theo định danh volume thật (Windows: GUID volume, Unix: device id) thay vì so sánh dung lượng; không còn gộp nhầm hoặc bỏ sót các ổ cùng kích thước/free.

## [0.3.0] - 2026-11-20

### Thay đổi

- Bảng và kết quả CLI (`agm ls`, `quota`, `cost`, `ps`, `log`, `inbox`, `budget ls`, `cleanup`, `scan`) chuyển sang tiếng Anh; JSON không đổi.
- `agm cost`: hàng `TOTAL` thành **SUM** in đậm, cộng mọi cột kể cả USD; cột số căn phải.
- `agm tui`: lệnh gõ đầy đủ `reply`, `done`, `send`, `cleanup`, `interrupt`, `kill`, `policy`, `view`, `quit` (chữ cái đầu vẫn dùng được). `send` nhận loại tin tiếng Anh `ASSIGN|REPORT|ERROR|QUESTION|BLOCKED|PASS|FAIL` (mã tiếng Việt cũ vẫn nhận; CSDL và `agm send --type` giữ mã tiếng Việt). Nhãn loại tin trong RECENT MESSAGES hiện bằng tiếng Anh.
- Bảng TERMINALS của TUI: `name` (chấm `●` tô màu theo trạng thái), `agent`, `model`, `effort`, `where` (vị trí herdr `workspace / tab`), `task`, `tokens`, `ctx`, `last msg` (`→`/`←` + loại tin, có màu), `status`.
- TUI in đầy đủ (lướt chuột để xem phần trên), xoá màn hình và lịch sử cuộn trước mỗi lần vẽ nên không còn khung lặp; chỉ vẽ lại khi dữ liệu đổi hoặc sau khi gõ lệnh; tự nhận bề rộng pane (`COLUMNS` để ghi đè).
- Model OpenCode được lưu dạng `providerID/id` (lần quét đầu sau nâng cấp nạp lại `opencode.db` một lần, không đếm trùng). Billing tra theo model đã khai, nếu không thì theo tiền tố provider; thêm `[providers."opencode-go"] billing = "subscription"` vào cấu hình mặc định.
- Ghép terminal OpenCode với phiên mới nhất cùng thư mục, kể cả phiên bắt đầu muộn hơn 10 phút hoặc qua `/new`; liên kết thủ công không bị đổi.
- TUI chuyển sang giao diện tiếng Anh có màu ANSI; bảng co giãn theo `COLUMNS` (60–200, mặc định 110), đo đúng độ rộng Unicode (CJK/emoji) và lọc mọi chuỗi điều khiển CSI/OSC trong dữ liệu hiển thị.
- `agm cleanup` an toàn hơn: kiểm lại trạng thái mới nhất, app, thời điểm tạo và thư mục của cả phiên cũ lẫn phiên kế nhiệm trước khi dọn; luôn cần một lần gõ xác nhận, kể cả khi có `--yes`.
- Bàn giao phiên Claude/Codex chỉ hoàn tất khi đọc được trạng thái sống mới nhất; lỗi đọc không còn dựa vào trạng thái `done` đã lưu.
- Hạn mức gói hiển thị theo **phần còn lại** (giảm dần từ 100%, như Codex `/status` và agy `/usage`) trong `agm quota`, TUI (`PLAN QUOTA (left)`) và statusline Claude (`5h 76% left`). JSON của `agm quota` giữ `used_percent` và thêm `left_percent`. Ngưỡng `agm budget set provider:…` vẫn tính theo % **đã dùng**.
- Thợ OpenCode `agm-worker` (`.opencode/agent/agm-worker.md`) mặc định dùng `opencode-go/deepseek-v4.1-flash` thay cho `openai/gpt-6.1-sol`, để thợ thường không tiêu chung hạn mức ChatGPT/Codex; vẫn ghi đè được bằng `opencode run --model`.

### Thêm mới

- **USD theo giá niêm yết** cho mọi model trong `agm cost`, `agm cost --summary` và dòng USAGE của TUI: bảng giá dựng sẵn `assets/prices.toml` (ghi đè bằng `[models."<id>".price]`), tự khớp `provider/id`, hậu tố ngày và hậu tố effort của agy; id `-free` tính $0; model chưa biết giá hiện `?`, tổng có phần chưa biết giá hiện `≥ $x`. JSON có `value_usd` và `unpriced_tokens`; `cost_usd` vẫn là tiền thực trả của model tính theo API (`billed (API)` trong `--summary`).
- `agm tui`: lệnh `view` chọn tối đa 3 bảng (`quota`, `usage`, `terminals`, `budgets`, `inbox`; mặc định `quota terminals inbox`, được nhớ); RECENT MESSAGES luôn hiện ngay trên thanh lệnh.
- Theo dõi effort của phiên (Codex `effort`, Claude Code `effort`, `variant` của OpenCode, hậu tố tên model agy); schema CSDL v4 thêm cột `sessions.effort`.
- Cửa sổ ngữ cảnh của model OpenCode: `providers.toml` (`[models."<providerID/id>"]` rồi `[models."<id>"]`) luôn thắng; nếu thiếu, `agm` đọc `limit.context` từ danh mục của OpenCode (`opencode api GET /api/model`, cache trong tiến trình). Nhờ đó `ctx %`, `ctx_warn` và `ctx_rotate` hoạt động với `opencode/*`, `opencode-go/*`; model không có ở đâu vẫn để trống, không đoán.
- Hạn mức gói của agy: ba provider `agy-gemini`, `agy-3p` (Claude/GPT qua agy, tách khỏi hạn mức Claude Code) và `agy-argon`, đọc qua `agy --print /usage` (không tốn token). Daemon đọc trên luồng riêng mỗi `[policy].agy_quota_poll_min` phút (mặc định 15, `0` = tắt); `agm quota --refresh` đọc ngay. Dùng được cho ngân sách, vd `agm budget set provider:agy-gemini:10080 --soft 80 --hard 95`.
- Hạn mức gói Codex từ nguồn tươi (0 token): `agm quota --refresh` và daemon (`[policy].codex_quota_poll_min`, mặc định 15 phút) đọc `codex app-server` (`account/rateLimits/read`), ghi provider `codex` (cửa sổ 300/10080 phút); lỗi/không đăng nhập/timeout không ghi dữ liệu giả. Thêm cấu hình `[policy].quota_stale_min` (mặc định 60 phút) và `[policy].codex_quota_poll_min`.
- Hạn mức gói OpenCode Go (0 token): `agm quota --refresh` và daemon (`[policy].opencode_quota_poll_min`, mặc định 15 phút) đọc `opencode api GET /api/experimental/usage/limits`, ghi provider `opencode-go` với 3 cửa sổ `5h`/`7d`/`mo` (300/10080/43200 phút). Hiển thị nhãn `limited` (đỏ) khi bị chặn; dữ liệu stale (tuổi hoặc usage `opencode-go/*` mới sau lần quan sát) được coi như chưa có cho policy/ngân sách. Hỗ trợ ngân sách `provider:opencode-go:<window>` (vd 300). Go Console vẫn là nơi xem Extra Usage/budget.

### Sửa lỗi

- Dữ liệu hạn mức gói cũ được đánh dấu `stale` (`agm quota` bảng chữ + `--json`: `stale`, `observed_age_s`; TUI: `stale · seen … ago` xám) khi quá `[policy].quota_stale_min` hoặc khi có usage mới cùng gói sau thời điểm quan sát; policy/ngân sách `provider:` coi dữ liệu stale như chưa có dữ liệu. Bảng chữ không còn vẽ thanh/% tươi cho dòng stale.
- `agm send` gửi được cho agent đang ở trạng thái `done` (vừa xong lượt, không làm việc). Trước đây `hc send --if idle` luôn từ chối trường hợp này; agent đang `working`/`blocked` vẫn không bị gõ chen.
- Cửa sổ hạn mức đã reset mà chưa có số liệu mới: không còn hiển thị số cũ, và ngân sách `provider:` không còn báo động theo số cũ (vd 96% đã dùng trước khi reset).
- Phiên OpenCode chỉ có message assistant lỗi/0 token không còn bị gắn cảnh báo giả `unknown format?`; Codex/Claude/agy giữ nguyên cảnh báo.
- `agm spawn`: giữ nguyên từng đối số sau `--` (không gộp), chỉ gộp khi `<template>` là template của hc; trên Windows tự dự phòng khi `hc run <template>` lỗi `cannot start "sh"` bằng cách chạy thẳng `command:` của template và gửi thân template + nhiệm vụ vào terminal; xoay vòng kiểm tra mở được phiên kế nhiệm trước khi kill phiên cũ.

## [0.2.0] - 2026-11-19

### Thêm mới

- Schema CSDL v3 (thêm cột idempotent, migration có rollback; chỉ mục theo thời gian cho thống kê).
- `agm manage <t>`: bật quản lý cho phiên Claude Code/Codex mở tay (lưu lệnh khởi chạy đã lọc; chỉ người dùng xác nhận mới bật được).
- Xoay vòng phiên Claude Code/Codex đã quản lý: yêu cầu bàn giao rồi mở phiên kế nhiệm; **phiên cũ không bao giờ bị kill tự động**, chỉ đánh dấu đã bàn giao. Xoay vòng thợ OpenCode giữ nguyên.
- `agm cleanup [t…] [--all]` và lệnh `c` trong TUI: dọn thủ công phiên đã bàn giao (cần người dùng xác nhận); TUI cảnh báo đỏ khi phiên cũ và mới cùng chạy một thư mục.
- Thống kê theo giờ máy: `agm cost --summary` (24h / hôm nay / tháng này + biểu đồ 4 tháng), `agm cost --by month`, `--window 24h|today|month|4months`, `agm scan --since YYYY-MM-DD`; TUI tự backfill tháng còn thiếu.
- Đọc phiên tương tác của Antigravity CLI (`agy`) từ `transcript.jsonl` trong mọi lần quét; ghép terminal `antigravity` theo thư mục; tránh đếm trùng với `agm ask`.

### Sửa lỗi

- Sửa việc bỏ sót token transcript agy và bổ sung backfill `cwd` đến muộn.
- Khi model tính phí API chưa có giá, tổng USD được ghi nhận là chưa xác định thay vì báo sai.
- Sửa mở cơ sở dữ liệu sau migration để không lấy write lock; lọc nhiễu Codex 0.170.

## [0.1.0]

Bản phát hành đầu tiên: đo token/hạn mức Codex, Claude, OpenCode và agy; daemon; hộp thư; gửi tin giữa agent; spawn; ngân sách; xoay vòng thợ OpenCode; TUI.
