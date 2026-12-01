# Review của Copilot — agm 0.9.0 (headless runs, English kinds, ẩn/xoá tin cũ)

Review chỉ đọc (diff chuẩn bị sẵn + spec, `--deny-tool shell --deny-tool write`), nhánh `feat/agm-runs-messages`.
Kết luận gốc: `VERDICT: FAIL` (5 Major, 1 Minor). Claude phân loại từng điểm bên dưới.

## Đã sửa

| # | Mức | Phát hiện | Cách sửa |
|---|-----|-----------|----------|
| 2 | Major | `tasks`: cổng xanh nhưng không thêm `#[test]` thì `continue` mà không `finish` — run kẹt `running` hoặc bị trap ghi `abandoned` | `finish --status failed --reason no_tests --tests a:b`, model cuối kèm `--stop` |
| 3 | Major | `git add/commit` lỗi (vd hook từ chối) vẫn ghi `done` với SHA cũ | Lỗi commit → `failed --reason gates --detail "git commit failed: …" --stop`, dừng task |
| 4 | Major | `retake` không truyền `--retake-of/--note`, không đặt `WT/PLAN` | `start_run` dùng `--retake-of` + `--note`; đọc `worktree/plan/task/batch` của run cũ; lấy prompt từ `agm run prompt <id>`; run không có task chạy theo kiểu `one` |
| 5 | Major | Model bị dùng như tên công cụ (`codex/gpt-6.2-sol` rơi sang OpenCode) | `split_model`: `codex`, `codex:<m>`, `copilot[:<m>]`, còn lại là OpenCode `provider/model` (đúng spec); `copilot` không còn nhận `--model copilot` |
| 6 | Minor | Enum `kind` trong schema MCP chỉ có tiếng Anh dù mô tả nói nhận tiếng Việt | Enum = 7 tên tiếng Anh + 7 mã tiếng Việt cũ |

Claude tìm thêm khi đối chiếu spec:

- Prompt cho worker thiếu đoạn hướng dẫn `agm send parent --type REPORT` / `agm send user --type QUESTION` (mục tiêu chính của 0.9.0) — đã thêm cho `tasks`, `one`, `retake`.
- `one` dùng `$WT` chưa gán; `-- TOOL-ARGS` bị bỏ qua — đã sửa.
- `tests/run_script_test.rs` **không biên dịch trên Linux** (`&TempDir` thay cho `&Path`), không đặt `AGM_RUN_TOOL_OVERRIDE` nên stub không bao giờ chạy, và `tasks_done_path` thiếu `#[test]`. Các test chỉ chạy trên unix nên cổng Windows không thấy; CI Linux sẽ đỏ. Đã viết lại; 10/12 test đỏ với script cũ, xanh với script mới.
- Worker tự `git reset` (Task 14 của chính nhánh này đã gộp commit Task 13): script giờ so HEAD trước/sau worker, khác thì `failed` + `--stop`. Prompt thêm "Do NOT … reset".

## Không sửa (có lý do)

| # | Mức | Phát hiện | Lý do |
|---|-----|-----------|-------|
| 1 | Major | Worker xoá `AGM_RUN_ID` cho tiến trình con thì thoát allowlist và được xếp là Agent | Đúng như spec thiết kế: `AGM_RUN_ID` là nhãn ghi nguồn, không phải ranh giới bảo mật ("a worker can unset it. The security boundary stays …"). Không có biến này, tiến trình con được đối xử y như worker headless trước 0.9.0 — `authorize` (không bị nới) vẫn chỉ cho Agent dừng thợ OpenCode đã xác định qua `hc get`, và Codex/Claude vẫn được bảo vệ. Không phát sinh quyền mới. |
