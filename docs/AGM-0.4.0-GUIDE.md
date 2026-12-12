# agm 0.4.0: chức năng mới, cách tiếp cận và hướng dẫn sử dụng

> Áp dụng cho `agmag` **0.4.0** (merge vào `main` ngày 2026-11-22, commit `577ea3b`); các thay đổi **0.5.0–0.8.0** nằm ở [§10](#10-từ-050-đến-070) và [§11](#11-agm-080-phase-4).
> Hướng dẫn khóa và nâng cấp bên dưới đã cập nhật cho **0.12.0**; khóa thư mục của 0.9/0.10.1 không còn áp dụng. Các thay đổi của **0.10.0–0.10.3** nằm rải trong §10–§11, còn Đợt 3 (0.11.0–0.11.4) ở [§12](#12-agm-011x-đợt-3).
> Kế hoạch triển khai gốc: [`docs/superpowers/plans/2026-11-22-agm-mcp-branch-phase1.md`](superpowers/plans/2026-11-22-agm-mcp-branch-phase1.md).
> Đặc tả đề xuất: `D:\.harnessing\agent-tutorial\AGM-UPGRADE-SPEC.md`. Đây là Phase 1 của spec; Phase 2 (workflow) và Phase 3 (skills over MCP, TUI workflow, chặn cứng ngân sách provider) đã phát hành trong 0.6.0/0.7.0, Phase 4 trong 0.8.0 (xem §10 và §11).

---

## Mục lục

1. [Tổng quan: 0.4.0 thêm gì và để làm gì](#1-tổng-quan)
2. [Cách tiếp cận và các quyết định thiết kế](#2-cách-tiếp-cận-và-các-quyết-định-thiết-kế)
3. [Cài đặt hoặc nâng cấp](#3-cài-đặt-hoặc-nâng-cấp)
4. [`agm branch`: sổ BRANCHES.md có khóa](#4-agm-branch-sổ-branchesmd-có-khóa)
5. [`agm mcp`: MCP server cho agent](#5-agm-mcp-mcp-server-cho-agent)
6. [Quy trình mẫu cho BOT-CEO, Copilot và thợ](#6-quy-trình-mẫu)
7. [Các sửa lỗi và gia cố đi kèm](#7-các-sửa-lỗi-và-gia-cố-đi-kèm)
8. [Xử lý sự cố](#8-xử-lý-sự-cố)
9. [Giới hạn đã biết và bước tiếp theo](#9-giới-hạn-đã-biết-và-bước-tiếp-theo)
10. [Từ 0.5.0 đến 0.7.0](#10-từ-050-đến-070)
11. [agm 0.8.0 (Phase 4)](#11-agm-080-phase-4)
12. [agm 0.11.x (Đợt 3)](#12-agm-011x-đợt-3)

---

## 1. Tổng quan

0.4.0 giải quyết hai điểm nghẽn mà spec nêu ra:

| Vấn đề trước 0.4.0 | Giải pháp ở 0.4.0 |
|---|---|
| Agent gọi `agm send` / `agm spawn` qua PowerShell hay lỗi cú pháp (cờ `--type`, ngoặc kép lồng nhau, mã tiếng Việt có dấu cách như `"BÁO CÁO"`). | **`agm mcp`**: agent gọi tool có JSON Schema (`agm_send`, `agm_spawn`, …), không phải gõ dòng lệnh. |
| BOT-CEO tự `mkdir .agents/.runtime/locks/branches` để khóa `BRANCHES.md`. Nếu phiên chết giữa chừng, khóa bị kẹt và phải chờ 10 phút rồi xóa tay. Ghi tệp bằng Edit tool có thể hỏng nếu hai bên ghi cùng lúc. | **`agm branch get/set`** và tool **`agm_branch_update`**: ghi dưới khóa, dùng tệp tạm rồi đổi tên đè, kiểm tra hợp lệ trước khi ghi. Từ 0.10.2, kernel tự nhả khóa khi tiến trình thoát, thay cơ chế thu hồi sau 60 giây. |

Tóm tắt các chức năng mới:

- **`agm branch get <ENTRY>`**: đọc một mục `### <lane>/<slug>` trong `BRANCHES.md`.
- **`agm branch set <ENTRY> key=value ...`**: sửa hoặc tạo mục dưới khóa, có kiểm tra `status: ready`.
- **`agm mcp`**: MCP server qua stdio với 7 tool: `agm_send`, `agm_inbox`, `agm_ps`, `agm_quota`, `agm_spawn`, `agm_branch_get`, `agm_branch_update`. Từ 0.5.0 có thêm `agm_approval_check` (chỉ đọc), 0.6.0 thêm `agm_workflow_submit`/`agm_workflow_status` (tổng 10 tool), 0.7.0 thêm lọc theo vai và `resources` cho `skill://` (xem §10).
- **Không có** tool nào để kill, interrupt, manage, cleanup, reply hay done qua MCP. Những việc đó vẫn **chỉ người dùng** làm được, bằng CLI.

Mọi lệnh của 0.3.3 giữ nguyên hành vi và cờ, trừ một chỗ: `--role` giờ được chuẩn hóa (xem §7).

---

## 2. Cách tiếp cận và các quyết định thiết kế

### 2.1. Không thêm phụ thuộc, không async

- MCP server chạy **đồng bộ** trên `std::io`: đọc từng dòng stdin, trả từng dòng stdout. Không cần `tokio` và không thêm crate nào.
- Mỗi client (Claude Code, OpenCode) tự khởi chạy một tiến trình `agm mcp` riêng. Tiến trình này mở `~/.agmag/agm.db` (SQLite WAL) như mọi lệnh `agm` khác, nên chạy song song được với `agm daemon` và CLI.

### 2.2. MCP là "agent", không bao giờ là "user"

agm dựa vào việc phân biệt **người dùng** và **agent** để bảo vệ phiên Claude/Codex: chỉ người dùng mới được kill hay interrupt chúng. MCP giữ nguyên ranh giới này bằng cấu trúc, không chỉ bằng quy ước:

1. **Danh sách tool cố định đúng 7 cái.** Không tool nào bọc `kill`, `interrupt`, `manage`, `cleanup`, `reply` hay `done`. Có test bảo đảm danh sách không bị nới.
2. **Mã nguồn `src/mcp.rs` không bao giờ dựng `Caller::User`.** Một test đọc chính tệp nguồn để kiểm điều này.
3. **Danh tính người gọi đi qua đúng một hàm, `mcp_actor()`:**
   - Lấy `HC_TERMINAL_ID` của tiến trình (terminal herdr đang chạy client), đã bỏ khoảng trắng hai đầu.
   - Nếu biến này **thiếu, rỗng hoặc bằng `user`** (không phân biệt hoa thường) thì danh tính là **`agent`**.
   - Danh tính này dùng làm người gửi của `agm_send` và làm tên người thực hiện trong nhật ký của `agm_branch_update`.
   - Vì vậy không có cách nào khiến MCP gửi tin hoặc ghi nhật ký dưới tên `user`, kể cả khi ai đó đặt `HC_TERMINAL_ID=user`.
4. **Tham số lạ bị từ chối.** Mọi schema khai báo `additionalProperties: false` và server kiểm thật. Ví dụ gửi kèm `"from": "user"` sẽ bị trả lỗi, không bị lặng lẽ bỏ qua.

> MCP **không phải sandbox**. Agent có quyền shell vẫn gõ được `agm`/`hc` trực tiếp. MCP chỉ bảo đảm rằng **bản thân nó** không bao giờ hành động thay người dùng.

### 2.3. Khóa tệp HĐH cho BRANCHES.md (0.10.2)

- Tệp khóa là **`<thư mục chứa BRANCHES.md>/.agents/.runtime/locks/branches.lock`**, lấy độc quyền bằng `std::fs::File::try_lock`.
- Không có TTL, mã `owner` hay thu hồi khóa. Kernel nhả khóa khi đóng handle hoặc tiến trình thoát/chết; tiến trình tạm dừng vẫn giữ khóa.
- **Không bao giờ xóa tệp khóa**, kể cả sau khi nhả khóa. Tệp được dùng lại ở lần ghi sau; sự tồn tại của tệp không có nghĩa là khóa đang bị giữ.
- Thư mục `branches/` cũ được bỏ qua và giữ nguyên; agm 0.9/0.10.1 và script `mkdir` cũ không chặn lẫn với 0.10.2.
- **Chờ khóa tối đa 30 giây.** Hết thời gian thì báo `BRANCHES.md đang bị khóa tại <path> (quá 30s)`, kèm lý do tranh chấp nếu có.
- WSL và Windows không dùng chung khóa trên `/mnt/*`; không cập nhật cùng `BRANCHES.md` đồng thời từ hai môi trường.
- Mô hình TLA+: [khóa tệp](tla/BranchesFileLock.tla), [vòng đời workflow](tla/WorkflowLifecycle.tla), [xoay vòng phiên](tla/ManagedRotation.tla). [FINDINGS.md](tla/FINDINGS.md) ghi kết quả và giới hạn; phản ví dụ workflow/xoay vòng mới chỉ được tái hiện bằng test, chưa sửa hành vi sản phẩm.

### 2.4. Ghi tệp an toàn

Mọi lần sửa `BRANCHES.md` đều đi theo thứ tự sau:

1. **Ngoài khóa:** kiểm tên mục và giá trị trường, kiểm quyền ghi (thợ bị từ chối), kiểm tệp có tồn tại. Nếu cần kiểm `ready` thì chạy luôn `git status` và `git rev-parse` ở bước này.
2. **Lấy khóa.**
3. **Đọc tệp → sửa đúng khối của mục → kiểm `ready`.** Bước kiểm `ready` chỉ so sánh chuỗi với kết quả git đã lấy ở bước 1.
4. **Ghi ra `BRANCHES.md.tmp-<pid>-<n>` rồi đổi tên đè.** Bộ đếm `n` tránh trùng tên giữa các luồng trong cùng tiến trình.
   - Nếu Windows báo tệp đang bị giữ (mã 5, 32, 33, thường do Defender hoặc indexer), agm thử lại tối đa 10 lần, mỗi lần cách 50 ms.
   - Nếu vẫn lỗi, tệp tạm luôn bị dọn.
5. **Nhả khóa → ghi nhật ký** (`actions`, loại `branch`) cho cả trường hợp thành công lẫn thất bại.

Phần không bị sửa được giữ nguyên từng byte: kiểu xuống dòng (CRLF/LF), BOM UTF-8, các mục khác và các dòng chú thích.

### 2.5. Fail-closed và không tự đoán

- **`BRANCHES.md` phải có sẵn.** Nếu chưa có, agm báo lỗi chứ không tự tạo. Lý do: nếu agent truyền nhầm đường dẫn, một tệp mới ở chỗ sai sẽ "nuốt" cập nhật mà không ai hay.
- **Qua MCP, `branches_file` bắt buộc là đường dẫn tuyệt đối.** Thư mục làm việc của tiến trình `agm mcp` là nơi client được mở, thường là worktree của thợ, không phải checkout chính.
- **Muốn đặt `ready` mà thiếu `--worktree` thì bị từ chối,** không bỏ qua bước kiểm.

---

## 3. Cài đặt hoặc nâng cấp

> Trước `cargo install`, dừng daemon, TUI, board và mọi `agm mcp`. Windows không cho ghi đè `agm.exe` đang chạy; khóa cũ của agm 0.9/0.10.1 cũng không chặn lẫn với 0.10.2. Không dừng hay ngắt phiên Claude Code/Codex; đóng kết nối MCP bằng client.

```powershell
# 1. Dừng daemon cũ, đóng TUI, board và mọi agm mcp
agm daemon stop
Get-Process agm -ErrorAction SilentlyContinue   # phải không in gì; nếu còn: Stop-Process -Id <pid>

# 2. Cài bản mới
cd D:\Project\agmag
cargo install --path . --offline
agm --version                                    # agm 0.12.0 (bản hiện tại)

# 3. Chạy lại daemon
agm daemon --bg
```

### 3.1. Đăng ký MCP cho Claude Code

```powershell
claude mcp add -s user agm -- agm mcp
claude mcp list          # phải thấy dòng agm
```

Các phiên Claude đang mở phải khởi động lại mới thấy các tool `agm_*`.

### 3.2. Đăng ký MCP cho OpenCode

Thêm vào `opencode.json` **của profile quản lý hoặc review** (BOT-CEO, Copilot, reviewer). **Không** thêm vào profile thợ thường:

```json
{
  "mcp": {
    "agm": { "type": "local", "command": ["agm", "mcp"] }
  }
}
```

Lý do giới hạn theo profile: `agm_spawn` sinh được terminal giống hệt `agm spawn` ở CLI. Thợ thường không nên có quyền đó.

### 3.3. Kiểm tra nhanh sau khi cài

Kiểm tra giao thức trực tiếp, không cần client:

```powershell
@'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"0"}}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"agm_ps","arguments":{}}}
'@ | agm mcp
```

Kết quả đúng là ba dòng JSON:
- dòng 1 có `"serverInfo":{"name":"agm","version":"0.8.0"}`;
- dòng 2 liệt kê 10 tool;
- dòng 3 có `"isError":false` và danh sách terminal.

Kiểm tra với client thật:
1. Trong một phiên Claude **chạy dưới herdr**, bảo nó gọi `agm_send` tới `user` với `kind: REPORT`.
2. Chạy `agm inbox`: mục mới phải ghi người gửi là **địa chỉ terminal** (ví dụ `t5`), không phải `user`.

---

## 4. `agm branch`: sổ BRANCHES.md có khóa

### 4.1. Định dạng một mục

```markdown
### tap-hoa/low-stock
- status: ready
- lane: ceo-tap-hoa
- tier: vừa
- head: 9f8e7d6c5b4a
- base: 1a2b3c4d5e6f
- depends_on: -
- migration: no
- touches_hotspot: -
- summary: Cảnh báo hàng sắp hết khi tồn dưới ngưỡng cấu hình
- verify: npm test — 42 passed
- review: .agents/reviews/tap-hoa--low-stock-1.md@3c2b1a0f9e8d opencode/non-openai, 0 bắt buộc sửa
- docs: không đổi
- registered: 2026-11-22T08:40+07:00
- git: -
```

| Thành phần | Quy tắc |
|---|---|
| Tên mục (`ENTRY`) | `<lane>/<slug>`, đúng **một** dấu `/`. Mỗi phần dài 1–64 ký tự, chỉ gồm `a-z 0-9 . _ -` (chữ thường). |
| Tiêu đề | Dòng `### <lane>/<slug>`. Được phép có chú thích phía sau, ví dụ `### a/x   # ghi chú`. |
| Khối | Kéo dài từ tiêu đề tới dòng tiêu đề Markdown kế tiếp (`#`, `##`, `###`, …) hoặc hết tệp. |
| Dòng trường | `- khóa: giá trị`. Khi **đọc**, phần sau ` # ` (khoảng trắng, `#`, khoảng trắng) được coi là chú thích và bị bỏ. |
| Khóa hợp lệ | `status lane tier head base depends_on migration touches_hotspot summary verify review docs registered git` |
| Trạng thái hợp lệ | `wip blocked ready merging merged deployed needs-rebase failed` |
| Giá trị | Một dòng, không rỗng, không chứa ` # ` hoặc tab+`# `, không bắt đầu bằng `# ` và không chỉ là `#`. Lý do: những giá trị đó khi đọc lại sẽ bị cắt mất. `#12` vẫn hợp lệ. Muốn để trống thì ghi `-`. |
| Tiêu đề trùng | Nếu một mục xuất hiện hai lần, agm báo lỗi và không ghi. |

### 4.2. Đọc một mục

```powershell
agm branch get tap-hoa/low-stock --file D:\Project\shop\BRANCHES.md
# status: ready
# lane: ceo-tap-hoa
# ...

agm --json branch get tap-hoa/low-stock --file D:\Project\shop\BRANCHES.md
# {"entry":"tap-hoa/low-stock","fields":[["status","ready"],["lane","ceo-tap-hoa"],...]}
```

Nếu mục không có, lệnh thoát với mã 1 và báo `không có mục <ENTRY> trong <PATH>`.

> Khi stdout không phải terminal (ví dụ khi pipe sang lệnh khác, hoặc agent chạy lệnh), `agm branch` mặc định in **JSON** giống như khi có `--json`. Dạng `khóa: giá trị` chỉ hiện khi bạn gõ trực tiếp trong terminal.

### 4.3. Ghi hoặc sửa một mục

```powershell
# Giữ chỗ khi bắt đầu chia việc
agm branch set tap-hoa/low-stock status=wip lane=ceo-tap-hoa tier=nhanh `
  "summary=Cảnh báo hàng sắp hết" touches_hotspot=core/models.py `
  --file D:\Project\shop\BRANCHES.md

# Báo sẵn sàng merge (bắt buộc có --worktree)
agm branch set tap-hoa/low-stock status=ready head=9f8e7d6c5b4a `
  "verify=npm test — 42 passed" "registered=2026-11-22T08:40+07:00" `
  "review=.agents/reviews/tap-hoa--low-stock-1.md@3c2b1a0f9e8d deepseek-v4-pro, 0 blocker" `
  --worktree D:\Project\shop.wt\low-stock --file D:\Project\shop\BRANCHES.md
```

- **`KEY=VALUE`:** tách ở dấu `=` **đầu tiên**, nên giá trị được phép chứa `=`. Giá trị có dấu cách thì bọc **cả cặp** trong ngoặc kép, như `"summary=..."`.
- **Mục chưa có:** được tạo mới ở cuối tệp. **Tệp** thì phải có sẵn.
- **Khóa đã có:** thay **cả dòng**, kể cả chú thích cũ.
- **Khóa mới:** chèn sau dòng trường cuối của mục.
- **Kết quả:** in `Updated <ENTRY> (created|changed)`. Với `--json`, in toàn bộ trường của mục sau khi ghi.
- **`--file`:** mặc định là `BRANCHES.md` trong thư mục hiện tại. Nên luôn truyền đường dẫn tuyệt đối tới checkout chính.

### 4.4. Bảo vệ `status: ready`

Từ 0.10.0, tệp review đã commit phải có dòng `verdict: PASS` hoặc `verdict: ĐẠT`
(cũng nhận `kết luận: ĐẠT`, không phân biệt hoa/thường, nhận in đậm/danh sách Markdown).
Dòng verdict đầu tiên được dùng; thiếu dòng hoặc FAIL / CHƯA ĐẠT / CONFLICT bị từ chối.
PASS có mục/tiêu đề Blocker là mâu thuẫn; mọi tag `class:` phải thuộc tập trong
`agm-reviewer-protocol`. Khi workflow lưu bản ghi PASS cho mục này, `review=` phải khớp
đường dẫn và SHA của bản ghi đó. `[branches].require_verdict = false` tắt kiểm tra verdict,
Blocker, tag `class:` và đối chiếu `review=` với bản ghi review của workflow.

Bảo vệ được kích hoạt khi:
- cập nhật đặt `status=ready`, **hoặc**
- cập nhật đổi `head` hoặc `review` của một mục **đã** `ready` (đổi `review` từ 0.4.1).

Khi đó, mọi điều kiện sau phải đúng:

| Điều kiện | Nếu sai |
|---|---|
| `head` là hex chữ thường dài 12–40 ký tự (lấy từ lần cập nhật hoặc từ tệp) | Bị từ chối. Khi lần cập nhật đặt `status=ready` kèm `head` sai, agm từ chối ngay mà không gọi git. |
| Có `--worktree` (CLI) hoặc `worktree` (MCP) | Bị từ chối. |
| `git status` trong worktree sạch | Bị từ chối, vì còn thay đổi chưa commit. |
| HEAD thật của worktree **bắt đầu bằng** `head` | Bị từ chối, vì SHA không khớp. |
| (0.4.1) `review` có dạng `.agents/reviews/<tệp>.md@<sha>` ở token đầu, `<sha>` hex 12–40 ký tự (lấy từ lần cập nhật hoặc từ tệp) | Bị từ chối: thiếu bằng chứng review hoặc sai định dạng. |
| (0.4.1) Tệp review đã **commit ở HEAD** và nhắc 7 ký tự đầu của `<sha>` | Bị từ chối: review chưa commit, hoặc review một commit khác. |
| (0.4.1) Từ `<sha>` tới HEAD không đổi tệp nào ngoài `.agents/` | Bị từ chối và liệt kê tệp đã đổi: mã sửa sau review, phải review lại. |
| (0.10.0) Với mục gắn với lượt workflow chưa bị huỷ, biên nhận gate trong CSDL phải khớp HEAD. SHA cũ được chấp nhận nếu là tổ tiên của HEAD và diff tới HEAD chỉ thay đổi tệp trong `.agents/`. | Bị từ chối và yêu cầu chạy lại gate. |

Khi bị từ chối, tệp **không đổi một byte**. Lần thử vẫn được ghi vào nhật ký `actions`.

> Guard chạy các lệnh git trước khi lấy khóa và từ chối nếu SHA sai hoặc git báo lỗi.

### 4.5. Ai được ghi

- Terminal có `role = worker` trong `agm.db` bị từ chối, kèm lời nhắc báo BOT-CEO qua `agm send`. Thợ sinh bằng `agm spawn` mặc định có vai trò này.
- BOT-CEO hoặc Copilot mở tay (không có role), hay chạy ngoài herdr, thì được ghi.
- Qua MCP, việc kiểm dùng danh tính `mcp_actor()` (xem §2.2).

### 4.6. Chuyển đổi từ giao thức `mkdir` cũ

- Không dùng `mkdir`/`rmdir` để khóa nữa: thư mục `.agents/.runtime/locks/branches` cũ không chặn được agm 0.10.2. Dùng `agm branch set` hoặc `agm_branch_update`; không xóa hay thay tệp `.agents/.runtime/locks/branches.lock`.
- `AGENTS-TUTORIAL.md`, `BOT-CEO.md`, `HERDR-CORE-BOT.md` và `docs/*.md` trong cả `agmag` lẫn `/mnt/d/.harnessing/agent-tutorial/` đã được cập nhật và đồng bộ theo từng bản `agm` (0.4.0 → 0.7.0).

---

## 5. `agm mcp`: MCP server cho agent

### 5.1. Giao thức

- **Truyền tải:** JSON-RPC 2.0 qua stdin/stdout, **mỗi dòng một thông điệp**. Stdout chỉ chứa JSON; mọi log đi ra stderr.
- **Phiên bản giao thức:** `2025-06-18`, `2025-03-26`, `2024-11-05`. Client xin phiên bản được hỗ trợ thì agm trả đúng phiên bản đó; xin bản khác thì agm trả `2025-06-18`.
- **Method:** `initialize`, `notifications/initialized` (không trả lời), `ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`, `resources/templates/list` (hai method sau từ 0.7.0).
- **Mã lỗi:**

| Tình huống | Phản hồi |
|---|---|
| Dòng không phải JSON hoặc không phải UTF-8 | `-32700`, server **chạy tiếp** |
| JSON là mảng (batch) hoặc không phải object | `-32600` |
| Method lạ | `-32601` |
| Tên tool lạ (ví dụ `agm_kill`) | `-32602 unknown tool: …` |
| URI `skill://` sai hoặc có đoạn `..` | `-32602`, không đọc tệp |
| Resource không tồn tại | `-32002 resource not found: …` |
| Tool chạy lỗi: tham số sai, bị từ chối, hệ thống lỗi | Kết quả `isError: true`, nội dung lỗi (tiếng Việt) nằm trong `content[0].text` |
| Tool thành công | `isError: false`; `structuredContent` là object JSON, `content[0].text` là bản in đẹp |

### 5.2. Bảng tool

| Tool | Tham số (bắt buộc **in đậm**) | Trả về (`structuredContent`) | Ghi chú |
|---|---|---|---|
| `agm_send` | **`to`**, **`kind`**, **`text`**, `task` | Bản ghi tin (`from`, `to`, `kind`, `status`, …) | `kind` nhận `ASSIGN REPORT ERROR QUESTION BLOCKED PASS FAIL`; tin được lưu bằng mã tiếng Anh, mã tiếng Việt của agm < 0.9 vẫn được nhận. Trong một lượt chạy, `to: "parent"` trỏ về terminal điều phối. `to: "user"` thì tin vào hộp thư (chỉ `QUESTION`/`BLOCKED` từ lượt chạy mới vào hộp thư, tin khác chỉ được ghi lại). Gửi tới terminal mà thất bại thì trả `isError: true` kèm chi tiết. |
| `agm_inbox` | `all` (bool) | `{"items": [...]}` | Mặc định chỉ lấy mục đang mở. |
| `agm_ps` | `all` (bool) | `{"terminals": [...]}` | Mặc định chỉ lấy terminal đang sống. |
| `agm_quota` | `task` | `{"quota": [...], "task": {"id", "tokens"} \| null}` | Đọc DB do `agm daemon` giữ mới; không quét log, không refresh. `providers.toml` hỏng thì báo lỗi. |
| `agm_spawn` | **`template`**, **`task`**, `role` (mặc định `worker`), `name`, `cwd`, `text` | `{"address": "t…"}` | Giống `agm spawn`: kiểm `max_workers`, ngân sách `task:<ID>` và (từ 0.6.1) sức khỏe máy — RAM/đĩa quá ngưỡng trả `isError: true` (`machine busy: …`), không có cờ bypass cho agent. `role` được chuẩn hóa. |
| `agm_branch_get` | **`branches_file`** (tuyệt đối, tên tệp `BRANCHES.md`), **`entry`** | `{"entry", "found", "fields"}` | Tệp chưa có thì trả `found: false`. |
| `agm_branch_update` | **`branches_file`** (tuyệt đối), **`entry`**, **`fields`** (object chuỗi→chuỗi), `worktree` | Toàn bộ trường của mục sau khi ghi, cùng `created` | Quy tắc như `agm branch set`; thợ bị từ chối. |
| `agm_approval_check` | **`action`**, `lane`, `task` | `{"decision", "action", "lane", "task", "source"}` | Chỉ đọc (0.5.0); cùng quy tắc và mã thoát như `agm approval check` (§10.1). |
| `agm_workflow_submit` | **`task_id`**, **`repo_cwd`** (tuyệt đối), `task_file`, `gate_cmd`, `tier`, `manager` | Bản ghi `TaskRun` | 0.6.0. Terminal vai `worker` bị từ chối; agent chỉ submit gate nằm trong `default_gate`/`gate_allow` (§10.2). |
| `agm_workflow_status` | `task_id` | `{"runs": [...]}` | 0.6.0. Không có `task_id` thì liệt kê lượt đang chạy. |

### 5.3. Ví dụ gọi tool

Agent gọi tool qua client; đây là dạng `arguments` cần truyền.

```json
// agm_send: báo cáo cho người dùng
{"to": "user", "kind": "REPORT", "task": "low-stock", "text": "Nhánh tap-hoa/low-stock ready tại 9f8e7d6c5b4a"}

// agm_send: giao việc cho Copilot
{"to": "copilot-git", "kind": "ASSIGN", "task": "low-stock", "text": "Merge tap-hoa/low-stock tại 9f8e7d6c5b4a, xem BRANCHES.md"}

// agm_spawn: sinh thợ
{"template": "worker-fast", "task": "low-stock", "cwd": "D:\\Project\\shop.wt\\low-stock", "text": "Đọc .agents/tasks/low-stock.md rồi làm"}

// agm_branch_update: báo sẵn sàng
{"branches_file": "D:\\Project\\shop\\BRANCHES.md",
 "entry": "tap-hoa/low-stock",
 "fields": {"status": "ready", "head": "9f8e7d6c5b4a", "verify": "npm test — 42 passed"},
 "worktree": "D:\\Project\\shop.wt\\low-stock"}
```

### 5.4. Những gì MCP **không** làm

| Muốn làm | Dùng cách này (chỉ người dùng) |
|---|---|
| Dừng hay ngắt một agent | `agm kill <t>` / `agm interrupt <t>` (phải gõ `y`) |
| Trả lời câu hỏi của agent | `agm reply <#> <text>` |
| Đóng mục hộp thư | `agm done <#\|a-b\|--kind K>` |
| Bật xoay vòng phiên | `agm manage <t>` |
| Dọn phiên đã bàn giao | `agm cleanup` |

Lưu ý: tin gửi qua MCP mà **không có** `HC_TERMINAL_ID` sẽ mang người gửi là `agent`. `agm reply` trên mục đó sẽ báo không có terminal để trả lời; hãy dùng `agm done <#>`.

---

## 6. Quy trình mẫu

### 6.1. BOT-CEO một lane (qua MCP)

1. **Xem tình hình:** `agm_ps`, `agm_quota` (kèm `task` nếu cần biết token đã dùng), `agm_inbox`.
2. **Đọc sổ chung:** `agm_branch_get` các mục có thể chạm cùng điểm nóng (`touches_hotspot`, `depends_on`).
3. **Giữ chỗ:** `agm_branch_update` với `fields: {"status":"wip","lane":"ceo-<lane>","touches_hotspot":"…"}`.
4. **Sinh thợ:** `agm_spawn` (template theo tier). Nếu đã chạm `max_workers` thì tool báo lỗi; chờ một thợ xong rồi gọi lại.
5. **Nhận báo cáo:** thợ gửi `agm_send` tới BOT-CEO với `kind: REPORT`. BOT-CEO đọc tin qua `agm_inbox` hoặc qua terminal của mình.
6. **Chốt nhánh:** sau khi audit, review và docs đều xong, gọi `agm_branch_update` với `status: ready`, `head: <SHA>`, `review: .agents/reviews/<ID>-<n>.md@<SHA đã review>` và `worktree`.
7. **Giao merge:** `agm_send` tới `copilot-git` với `kind: ASSIGN`.

### 6.2. Copilot (`copilot-git`)

1. Đọc các mục `ready` bằng `agm_branch_get` (hoặc `agm branch get`).
2. Đặt `status: merging` trước khi merge, sau đó `merged`/`deployed`, hoặc `needs-rebase`/`failed` kèm `git: <lý do hoặc đường dẫn log>`.
3. Báo kết quả bằng `agm_send` (`PASS`/`FAIL`) tới lane tương ứng.

### 6.3. Thợ (worker)

- Không ghi `BRANCHES.md`: agm sẽ từ chối.
- Báo cáo bằng `agm send` (CLI) hoặc `agm_send` (nếu profile có MCP):
  ```powershell
  agm send ceo-tap-hoa --type REPORT --task low-stock "Đã commit abc123, test 42/42"
  ```

---

## 7. Các sửa lỗi và gia cố đi kèm

| Thay đổi | Ảnh hưởng tới bạn |
|---|---|
| Nhiều tiến trình mở **DB mới tinh** cùng lúc không còn lỗi "database is locked": agm tự thử lại khi gặp BUSY/LOCKED lúc khởi tạo. | Mở nhiều phiên Claude có `agm mcp` ngay sau khi cài mới không còn bị lỗi. |
| `--role` / `role` được **chuẩn hóa** (bỏ khoảng trắng, chuyển chữ thường); role rỗng bị từ chối. | `Worker` hay `worker ` vẫn tính vào `max_workers` và vẫn bị chặn ghi `BRANCHES.md`. Terminal cũ có role trống được xoay vòng như `worker`. |
| `agm reply` trên mục MCP không rõ terminal báo lỗi rõ ràng. | Dùng `agm done <#>` cho những mục đó. |
| Git của bước kiểm `ready` chạy **trước** khi lấy khóa. | Git chậm không còn làm khóa bị thu hồi giữa chừng. |
| Đổi tên tệp thử lại khi gặp Windows mã 5/32/33. | Ít lỗi chập chờn hơn khi Defender quét `BRANCHES.md`. |
| Từ 0.6.1, spawn kiểm sức khỏe máy: `[policy].spawn_max_ram_pct` (95%), `spawn_warn_cpu_pct` (95%, chỉ cảnh báo), `spawn_cpu_samples` (5), `spawn_cpu_interval_ms` (1000), `spawn_min_free_disk_gb` (mặc định tắt). | RAM/đĩa quá ngưỡng → từ chối, ghi `spawn_busy`; CPU cao chỉ ghi `spawn_cpu_warn`. Xem bằng `agm sys --check [--samples N]` (mã thoát **0** / **7** khi busy). Chỉ người dùng TTY có `agm spawn --ignore-health`; agent, workflow và xoay vòng không bypass được. Lượt workflow gặp Busy thì đứng yên, ghi `resource_wait` một lần rồi thử lại. |
| Gate workflow hết hạn giờ dừng cả cây tiến trình bằng `sysinfo` (thay `taskkill /T /F`), từ chối nếu trong cây có Claude Code/Codex. | Không còn tiến trình `cargo`/`rustc` cháu giữ khóa `target/`; agm không bao giờ dừng phiên Claude/Codex. |

---

## 8. Xử lý sự cố

| Triệu chứng | Nguyên nhân thường gặp | Cách xử lý |
|---|---|---|
| `cargo install` báo lỗi ghi `agm.exe` | `agm daemon` (hoặc một `agm mcp`) đang chạy | Dừng daemon (§3), đóng các phiên Claude/OpenCode đang dùng MCP, rồi cài lại. |
| Claude không thấy tool `agm_*` | Chưa đăng ký, hoặc phiên mở trước khi đăng ký | `claude mcp list`, rồi mở phiên mới. |
| `agm_branch_*` báo lỗi `branches_file` | Đường dẫn tương đối, hoặc tên tệp không phải `BRANCHES.md` | Truyền đường dẫn tuyệt đối tới `BRANCHES.md` ở checkout chính. |
| Báo "không thấy … — tạo tệp BRANCHES.md trước" | Tệp chưa có (agm không tự tạo) | Tạo tệp có một dòng tiêu đề (ví dụ `# BRANCHES`) rồi gọi lại. |
| "BRANCHES.md đang bị khóa … (quá 30s)" | Một tiến trình đang giữ khóa tệp | Đợi tiến trình nhả khóa rồi thử lại; không có TTL, không xóa tệp khóa để gỡ. |
| Đặt `ready` bị từ chối | Thiếu `--worktree`, worktree còn thay đổi, `head` sai định dạng hoặc không khớp HEAD | Commit hết, `git rev-parse HEAD` trong worktree, rồi dùng 12+ ký tự đầu của SHA làm `head`. |
| "thợ (…) không được ghi BRANCHES.md" | Terminal gọi có role `worker` | Thợ báo BOT-CEO qua `agm send`; BOT-CEO ghi thay. |
| `agm_send` trả `isError` "gửi tới … thất bại" | Terminal đích không tồn tại hoặc không nhận input | `agm_ps` xem địa chỉ hoặc tên đúng; tin vẫn được lưu với trạng thái `failed`. |
| `agm_quota` trả số liệu cũ | `agm daemon` không chạy | Chạy lại daemon (§3), hoặc gõ `agm quota --refresh` ở CLI. |
| Thấy tệp `.agents/.runtime/locks/branches.lock` sau khi agm thoát | Tệp khóa được giữ lại để dùng tiếp | Bình thường; không xóa tệp. Thư mục `branches/` hay `branches.stale-*` cũ không còn được 0.10.2 sử dụng. |
| Spawn báo `machine busy: …` | RAM hoặc đĩa vượt ngưỡng `[policy].spawn_max_ram_pct` / `spawn_min_free_disk_gb` | `agm sys --check` xem lý do rồi đợi tải giảm; chỉ người dùng TTY mới thêm `--ignore-health`. |

---

## 9. Giới hạn đã biết và bước tiếp theo

### 9.1. Giới hạn của 0.4.0

- **MCP không phải sandbox.** Agent có shell vẫn gọi CLI được. Muốn hạn chế thật thì giới hạn **profile** nào được bật MCP (§3.2).
- **`agm_spawn` nhận lệnh thô** khi `template` không phải template thật, giống CLI `agm spawn`. Đây là lý do profile thợ chỉ nên mount `agm mcp --role worker` (không thấy `agm_spawn`), còn profile quản lý/review mới dùng `agm mcp` đầy đủ.
- **Khóa thư mục cũ có lỗi tranh chấp F1/F2/F3; 0.10.2 thay bằng khóa tệp HĐH** (xem §2.3). Không hỗ trợ xóa/thay tệp khóa đang bị giữ từ bên ngoài; Windows chặn việc này, còn Unix không thể ngăn unlink từ bên ngoài.
- **Quy tắc giá trị một dòng:** các trường `verify`/`review` dài nên tóm tắt và trỏ tới tệp log hay tệp review.
- **Thứ tự khóa khi thêm qua MCP:** các khóa **mới** trong `fields` được chèn theo thứ tự chữ cái (vì JSON object không giữ thứ tự). Khóa đã có thì giữ nguyên vị trí.

### 9.2. Phase 2 và 3 trong spec (đã phát hành)

- **Phase 2 (0.6.0):** `agm workflow` và bảng `task_runs` (schema **v6**), engine bền vững trong `agm daemon`, Deterministic Gate 0 token, tự nâng `tier` sau 2 lần fail, cùng `agm log --grep` — xem [§10.2](#102-agm-workflow-engine-bền-vững-trong-daemon-060) và [§10.3](#103-agm-log-tìm-kiếm-060).
- **Phase 3 (0.7.0):** skills over MCP (`skill://`), lọc tool theo vai, mục workflow trong `agm tui`, và `agm budget … --action block` cho provider — xem [§10.5](#105-skills-over-mcp-070) và [§10.6](#106-chặn-cứng-ngân-sách-provider-070).
- **Phase 2b/3b (0.8.0):** gate shell chọn được, tự cập nhật `BRANCHES.md` khi `ready`, chạy lại gate sau docs, FTS5 trigram, tự resume `paused`; skill vận hành built-in, percent-decoding `skill://`, MCP `prompts`, chặn provider cho phiên kế nhiệm Claude/Codex, pidfd trên Linux — xem [§11](#11-agm-080-phase-4).

---

## 10. Từ 0.5.0 đến 0.7.0

> Phần này bổ sung cho bản 0.4.0 ở trên; hành vi cũ giữ nguyên.

### 10.1. Ủy quyền runtime (0.5.0)

`agm approval check <action> [--lane <L>] [--task <T>]` kiểm theo whitelist `[policy].delegated_actions` hoặc grant còn hiệu lực, in JSON và thoát **0** allowed / **5** requires_human / **6** hard-prohibited. Tool MCP tương đương là `agm_approval_check` (chỉ đọc). Chỉ người dùng ở terminal tương tác mới tạo/thu hồi được grant (`agm approval add|revoke`); `agm approval ls` ai cũng đọc được.

### 10.2. `agm workflow`: engine bền vững trong daemon (0.6.0)

`agm daemon` sở hữu engine; mỗi đầu việc là một dòng `task_runs` trong `agm.db` (hiện tại schema v12). CSDL tự migrate, thêm `retire_pending`, `gate_sha` mặc định NULL và `review_cap_extra` mặc định `0` từ 0.10.3. Lệnh:

| Lệnh | Việc |
|---|---|
| `agm workflow submit <ID> --repo <PATH> [...]` | Đưa việc vào hàng đợi; daemon tạo worktree/nhánh. Cờ: `--task-file`, `--gate`, `--tier`, `--manager`, `--worktree`, `--branch`, `--base`, `--review-template`, `--docs-template`. |
| `agm workflow ls [--all]` | Liệt kê lượt đang chạy (hoặc cả lượt đã xong). |
| `agm workflow show <ID> [--json]` | Xem toàn bộ trường của một lượt. |
| `agm workflow resume <ID> [--extra-round]` | Tiếp tục lượt `paused`/`needs_attention`; hết vòng review thì cần cờ cấp thêm một vòng. |
| `agm workflow cancel <ID>` | Huỷ lượt; không kill phiên Claude/Codex. |

Trạng thái: `queued` → `spawning` → `working` → `reviewing` → `docs_updating` → `ready`; rẽ nhánh `paused` (có câu hỏi/chặn cần người) và `needs_attention` (hết vòng review hoặc lỗi). Gate chạy 0 token trước khi gọi reviewer và yêu cầu worktree sạch. Hai lần fail cùng tier → tự nâng `fast → mid → strong`; fail ở `strong` → `needs_attention` + hộp thư. `agm policy off` dừng engine; daemon khởi động lại không spawn trùng.

Từ 0.10.3, `agm workflow resume <ID> --extra-round` cấp thêm đúng một vòng khi dừng vì hết vòng review; thiếu cờ thì từ chối. Lý do dừng khác vẫn resume không cần cờ, truyền cờ thì bỏ qua. `needs_attention` là điểm dừng chờ người dùng, không tự tiến triển.

Ý định thu hồi reviewer (`retire_pending`) được lưu cùng chuyển bước và xử lý trước khi tiếp tục sau lần khởi động lại daemon. Chỉ tự dừng OpenCode; reviewer Claude Code/Codex còn chạy hoặc thu hồi OpenCode thất bại mở hộp thư `retire_manual` để người dùng xử lý. Không kill/interrupt Claude/Codex; tắt `retire_workers` thì chủ động giữ các terminal.

Khi `block_lint_bypass = true`, agm kiểm diff trước khi chạy `gate_cmd`. Gate chặn chỉ thị bỏ qua lint trong JS/TS, Python và Rust, thay đổi cấu hình lint/CI được bảo vệ, và thay đổi trong `.agents/memory/published/` hoặc `.ua/`. Với `pyproject.toml`, `Cargo.toml` và `package.json`, gate kiểm các mục lint và script liên quan để vẫn cho phép cập nhật phiên bản hoặc dependency ở các mục khác. Nếu bật thêm `require_commit_prefix`, commit phải có tiêu đề bắt đầu bằng `<ID task>:`. Commit chỉ sửa tệp trong `.agents/` được miễn quy tắc tiền tố.

Khi gate đạt, agm lưu biên nhận trong CSDL với SHA của HEAD, SHA gốc và dấu vân tay cấu hình đã commit. Bản JSON trong `.agents/.runtime/audit/<ID>.json` của repo chính dùng để tra cứu. Guard `ready` đọc biên nhận từ CSDL (xem §4.4).

Từ 0.10.3, bản JSON ghi `gate_sha` là commit thực sự chạy gate và `head_sha` là HEAD hiện tại. Khi khác nhau, có `gate_scope: .agents/-only diff`. `ready` luôn cần gate tại HEAD hoặc diff chỉ trong `.agents/` kể từ `gate_sha`; thiếu bằng chứng hoặc lỗi Git thì chạy lại gate.

Các khóa sau nằm trong `providers.toml`.

```toml
[branches]
require_verdict = true           # kiểm verdict và đối chiếu bản ghi review của workflow nếu có

[workflow]
fast_template = "worker-fast"
mid_template = "worker-mid"
strong_template = "worker-strong"
reviewer_template = "reviewer"   # "" = không có bước review
docs_template = ""               # "" = không có bước docs (mặc định)
default_gate = ""                # "" = không có; dùng khi submit không truyền gate
gate_allow = []                  # lệnh gate đầy đủ bổ sung cho agent được submit
block_lint_bypass = true
require_commit_prefix = false    # chỉ áp dụng khi block_lint_bypass bật
strict_brief = false             # từ 0.10.1: bắt buộc đủ 12 trường brief khi submit
retire_workers = true            # chỉ dừng thợ OpenCode bị thay thế
max_review_rounds = 2            # từ 0.10.0, mặc định đưa lượt chạy vào needs_attention sau hai review CHƯA ĐẠT
stage_timeout_min = 120
gate_timeout_min = 30
worktree_root = ""               # "" = <thư mục cha của repo>/<tên repo>.wt
```

Thứ tự chọn gate: `--gate` > `gate:` trong tệp task > `verify:` trong tệp task > `default_gate`. Caller là agent (MCP hoặc CLI không TTY) chỉ được submit lệnh trùng `default_gate` hoặc một mục `gate_allow` sau khi chuẩn hoá khoảng trắng; người dùng tương tác được dùng gate tuỳ ý và workflow chạy đúng chính tả đã cấu hình.

### 10.3. `agm log` tìm kiếm (0.6.0)

`agm log --grep <TEXT> [--task <ID>] [--kind <KIND>] [--limit N] [--json]` tìm trong `actions`, tin nhắn và lỗi workflow (`task_runs.last_error`) bằng SQLite `LIKE`, không quét log phiên và không tốn token. Lệnh cũ `agm log <SESSION> [--limit N] [--full]` giữ nguyên. `--task`/`--kind` lọc thêm; `--json` trả mảng kết quả.

### 10.4. Sức khoẻ máy và dừng cây tiến trình an toàn (0.6.1)

`agm sys --check [--samples N] [--json]` in `ok`, `ok (warn: …)` hoặc `busy: …`; thoát **0** khi ok (kể cả có cảnh báo) và **7** khi RAM hoặc đĩa vượt ngưỡng. CPU chỉ cảnh báo, không bao giờ chặn. `--samples N` đổi số lần đo CPU trong một lần gọi. JSON có `status`, `busy`, `warnings`, `ram_pct`, `cpu_avg_pct`, `cpu_samples`.

`[policy]` thêm:

```toml
spawn_max_ram_pct = 95        # % RAM đã dùng: từ chối spawn; bỏ = tắt
spawn_warn_cpu_pct = 95       # % CPU trung bình: chỉ cảnh báo; bỏ = tắt
spawn_cpu_samples = 5         # số lần đo, 1..=30
spawn_cpu_interval_ms = 1000  # tối thiểu theo sysinfo
# spawn_min_free_disk_gb = 5  # GB trống tối thiểu mỗi ổ: từ chối spawn; bỏ = tắt
```

Mọi đường spawn (CLI, MCP, workflow, xoay vòng) dùng chung một verdict: RAM/đĩa quá ngưỡng → từ chối, ghi action `spawn_busy`; CPU cao → ghi `spawn_cpu_warn` nhưng vẫn spawn. Chỉ người dùng ở TTY mới dùng được `agm spawn --ignore-health`; agent, MCP, workflow và xoay vòng không bao giờ bypass. Lượt workflow đang `queued`/`spawning` gặp Busy thì đứng yên, ghi `resource_wait` một lần rồi thử lại ở tick sau.

Khi dừng gate quá hạn hoặc dọn cây tiến trình (quota Codex/OpenCode, quét model OpenCode), agm dùng `sysinfo` thay `taskkill /T /F`: kiểm từng node và `start_time`, từ chối toàn bộ nếu cây có Claude Code hoặc Codex, nên `cargo`/`rustc` cháu không còn giữ khoá `target/`. Với `agm kill`/`agm interrupt`, agent chỉ dừng được app `opencode` khi `hc get` **mới** xác nhận; app khác hoặc không đọc được → từ chối và chuyển đề nghị vào hộp thư. Người dùng vẫn là người duy nhất dừng Claude Code/Codex (gõ `y`).

### 10.5. Skills over MCP (0.7.0)

`[skills] paths = ["…"]` trong `providers.toml` liệt kê thư mục gốc; agm quét **một cấp** các thư mục con có `SKILL.md` (tên lấy từ front matter `name` hoặc tên thư mục; cùng tên thì bản đầu tiên thắng; đường dẫn tương đối hoặc thiếu bị bỏ qua kèm cảnh báo). `agm skills ls [--json]` liệt kê; `agm skills resolve <a,b,…> [--json]` in đường dẫn tuyệt đối của `SKILL.md` theo đúng thứ tự đầu vào cho phiên headless không mount MCP.

`agm mcp` khai báo capability `resources` (`subscribe: false`, `listChanged: false`). `resources/list` trả `skill://index.json` cùng một mục ngắn cho mỗi skill; `resources/read` đọc `skill://<name>/SKILL.md`, `skill://<name>/references/<file>` và `skill://index.json`; `resources/templates/list` là tĩnh. URI có `..`/`.`, `\`, `:`, `?`, `#`, `%` hoặc đoạn rỗng bị từ chối (`-32602`).

`agm mcp --role R` giới hạn tool theo vai. Cờ và role của terminal trong `agm.db` được kết hợp, **cái hạn chế nhất thắng** (`--role` không bao giờ mở rộng quyền). Các vai `worker`, `explore`, `auditor`, `audit` chỉ thấy và gọi được `agm_send`, `agm_quota`, `agm_branch_get` cùng toàn bộ `resources/*`; mọi tool khác bị ẩn và từ chối trước khi có tác dụng phụ, ghi action `mcp_denied`. Nhờ vậy thợ có thể mount `agm mcp --role worker`; profile quản lý/review vẫn mount `agm mcp` đầy đủ.

### 10.6. Chặn cứng ngân sách provider (0.7.0)

Từ 0.10.3, khởi tạo xoay vòng là nguyên tử: mỗi terminal nguồn chỉ có một lượt đang hoạt động; `cancelled` là kết quả kết thúc hợp lệ. Lượt còn `pending` vì agent bận quá `handoff_timeout_min` mở một cảnh báo hộp thư `waiting_idle` cho mỗi lượt, không đổi trạng thái, gửi, dừng hay sinh phiên.

`[policy].spawn_wait_max_min = 30` đặt số phút chờ spawn kế nhiệm bị chặn do tải máy (mặc định `30`, tối thiểu `1`). Quá hạn thì chuyển `needs_attention`, giữ nguyên nguồn còn chạy, không kill/interrupt. OpenCode tính hạn `handoff_timeout_min + spawn_wait_max_min` từ lúc yêu cầu; Claude/Codex tính `spawn_wait_max_min` từ mốc bàn giao. Chặn provider trước yêu cầu hoặc ở `handoff_ready` không dùng hạn này mà dùng `[policy].provider_wait_max_min` (mặc định `0` = không hạn; xem 12.9).

```powershell
agm budget set provider:codex:10080 --soft 80 --hard 95 --action block
```

`--action block` chỉ hợp lệ cho scope `provider:<tên>:<phút>`. Trong `providers.toml`, ánh xạ template → provider bằng `[templates."<tên>"] provider = "<provider>"` (chỉ ánh xạ tường minh; agm không suy ra từ `command:`). Khi vượt ngưỡng cứng, mọi đường spawn template đó (CLI, MCP, xoay vòng, workflow) bị từ chối; workflow đứng yên chờ thay vì `needs_attention`. Dữ liệu quota stale hoặc thiếu được coi như chưa có nên không chặn. agm không kill phiên Claude/Codex.

```toml
[templates."worker-mid"]
provider = "codex"
```

---

## 11. agm 0.8.0 (Phase 4)

> Phase 4 hoàn tất các mục đã hoãn của Phase 2b/3b. Hành vi 0.4.0–0.7.0 giữ nguyên; thêm bốn khóa `[workflow]`, một khóa `[skills]`, hai cờ submit, schema v7/v8 và các tool MCP `prompts`.

### 11.1. Chọn shell cho gate

`[workflow].gate_shell` chọn shell chạy gate: `cmd`, `pwsh`, `powershell`, `sh` hoặc `bash`; bỏ trống (mặc định) là shell nền tảng (`cmd` trên Windows, `sh` trên Unix). `agm workflow submit` có thêm `--gate-shell SHELL` cho **người dùng tương tác**. Agent (MCP hoặc CLI không TTY) không bao giờ chọn được shell: nếu gửi `gate_shell`, lệnh bị từ chối với `gate shell can only be chosen by the user; agent runs use [workflow].gate_shell`. `agm_workflow_submit` không có tham số shell.

Trên Windows, `sh`/`bash` chỉ được tìm trong `PATH` và bỏ qua mọi ứng viên nằm dưới `%SystemRoot%`, nên `C:\Windows\System32\bash.exe` (launcher WSL) không bao giờ chạy gate trong một bản Linux. Shell không có trên `PATH` bị từ chối ngay khi submit (`gate shell <tên> not found on PATH`). Gate vẫn tách theo `;` và mỗi đoạn chạy trong một tiến trình shell riêng; với PowerShell, đoạn lỗi trả mã khác 0 đúng như lệnh gốc.

### 11.2. Bản ghi review và quy tắc HEAD chỉ đổi trong `.agents/`

Brief của reviewer yêu cầu: trước khi gửi verdict, ghi `.agents/reviews/<ID>-<n>.md` bắt đầu bằng `verdict: PASS` hoặc `verdict: FAIL`, nêu commit đã review (`<n>` là vòng review hiện tại) và **chỉ commit tệp đó**. Mỗi blocker có dòng `class: <tag>` thuộc tập cho phép trong skill reviewer; PASS không được có Blocker. Lượt chạy lưu `review_ref = .agents/reviews/<ID>-<n>.md@<sha>`, và trường này được dùng làm bằng chứng `review=` khi cập nhật `BRANCHES.md`. Mặc định tối đa hai vòng review thất bại trước `needs_attention`.

Khi kiểm HEAD có "đổi" so với SHA đã gate hay không, commit chỉ chạm `.agents/` (bản ghi review, log) **không** tính là đổi: review xong không kích hoạt thêm một lượt gate. Mọi lỗi git được coi là đã đổi (fail-safe: chạy lại gate). Ở trạng thái `ready`, `head` vẫn là HEAD thật, có thể gồm chính commit review.

### 11.3. Chạy lại gate sau bước docs

`[workflow].regate_after_docs` đã deprecated và không còn tác dụng từ 0.10.3; giữ khóa để cấu hình cũ vẫn nạp được. Dù đặt `false`, `ready` luôn cần gate tại HEAD hoặc diff chỉ trong `.agents/` kể từ `gate_sha`. Khi cần gate lại, lượt chạy về `gate_checking`; gate **đạt** và worktree sạch → `ready` ngay, không sinh reviewer/docs lần nữa; worktree bẩn → `needs_attention` (`uncommitted changes after gate`). Gate **fail** → `needs_attention` với `gate failed after docs stage: <dòng đầu>`, **không** nâng tier, không gửi phản hồi cho thợ. `agm workflow resume` từ trạng thái đó quay lại `gate_checking`; `docs_done` vẫn giữ nên lần đạt kế tiếp đi thẳng `ready`.

### 11.4. Tự cập nhật `BRANCHES.md` khi `ready`

`[workflow].update_branches` (mặc định `false`) bật việc tự đánh dấu mục `BRANCHES.md` khi lượt chạy `ready`. Tên mục lấy từ `--branch-entry REPO/SLUG` (MCP: `branch_entry`) và được kiểm hợp lệ ngay khi submit; mặc định là `<tên thư mục repo, đã chuẩn hoá>/<task id>`.

Việc ghi đi qua đúng guard review 0.4.1 (`agm branch set … status=ready`): worktree sạch, `head` = HEAD, tệp review đã commit và nêu 7 ký tự đầu của SHA, và từ SHA đó tới HEAD không đổi tệp nào ngoài `.agents/`. Guard từ chối (ví dụ bước docs sửa tệp ngoài `.agents/` sau review, hoặc lượt chạy không có bước review) thì **lượt chạy vẫn `ready`**, ghi action `workflow_branch` lỗi và mở hộp thư kèm lệnh `agm branch set <entry> status=ready head=<sha> review=<review> --worktree <wt> --file <BRANCHES.md>` để làm tay. Không có thử lại tự động.

### 11.5. Tự tiếp tục lượt `paused`

`[workflow].auto_resume = "answered"` (mặc định `"off"`) tự resume một lượt `paused` khi thợ đã trả lời: có tin nhắn mới gửi tới terminal của bước đang chờ, hoặc một action `reply` thành công nhắm tới terminal đó. Điều kiện: lượt đang `paused` từ `working`/`reviewing`/`docs_updating`, terminal còn `live`, không bị `blocked`, và có trả lời sau mốc tin nhắn đã xem. Lượt `needs_attention` **không bao giờ** tự resume; `agm reply` lỗi cũng không resume. Mỗi lần resume ghi action `workflow_resume` với chi tiết `<state> (auto: answered)`.

### 11.6. `agm log --grep` với FTS5 trigram

Schema v8 thêm hai bảng ảo FTS5 trigram (`actions_fts`, `messages_fts`). Mẫu `--grep` từ **3 ký tự** trở lên dùng chỉ mục này, nên tìm nhanh hơn và **không phân biệt hoa thường theo Unicode** (thay đổi hành vi có chủ đích). Mẫu ngắn hơn 2 ký tự vẫn dùng `LIKE` như trước; lỗi workflow (`task_runs.last_error`) luôn dùng `LIKE`. `--task`, `--kind`, `--limit`, thứ tự kết quả và dạng JSON không đổi. Migration từ v6/v7 chạy trong một lần `BEGIN IMMEDIATE` và giữ nguyên dữ liệu cũ.

### 11.7. Kỹ năng built-in và MCP prompts

`[skills].builtin` (mặc định `true`) thêm ba kỹ năng vận hành: `agm-worker-protocol` (đọc task, chỉ làm trong worktree, commit, báo cáo, không sửa `BRANCHES.md`, không kill), `agm-reviewer-protocol` (review `base..head`, chạy gate, ghi bản ghi review, gửi ĐẠT/CHƯA ĐẠT, không sửa code) và `agm-branch-ready-protocol` (guard `ready` 0.4.1 và cách gọi `agm branch set`/`agm_branch_update`). Kỹ năng trên đĩa trùng tên bị che khuất kèm cảnh báo. `resources/list` và `agm skills ls --json` đánh dấu `builtin: true`; `resources/read` trả nội dung nhúng cho `SKILL.md` (built-in không có `references/`). `agm skills resolve` ghi bản built-in vào `AGM_HOME/skills/builtin-0.8.0` trước khi in đường dẫn.

URI `skill://` giải mã percent-encoding (`%XX`, hex hoa/thường) cho tên và từng đoạn đường dẫn, rồi kiểm lại: byte phải là UTF-8, đoạn đã giải mã không được chứa `/`, `\`, `:`, `?`, `#`, NUL hay ký tự điều khiển, không rỗng/`.`/`..`; `%` đã giải mã được phép (`50%25.md` → `50%.md`). Mọi kiểm tra chạy **trước** khi chạm hệ tệp.

`agm mcp` khai báo thêm capability `prompts`: `prompts/list` trả một prompt cho mỗi kỹ năng trong danh mục (kể cả built-in, xếp theo tên) với tham số tùy chọn `request`; `prompts/get` nhận `name` và `arguments.request` (chuỗi), trả `SKILL.md` bọc thành `Apply the skill "<name>"[ to: <request>].`. Tên lạ, tham số lạ hay giá trị không phải chuỗi bị từ chối `-32602`; prompt chỉ đọc và mở cho mọi vai trò như `resources/*`.

### 11.8. Chặn provider cho phiên kế nhiệm Claude/Codex

Khi provider của phiên kế nhiệm (`codex` cho Codex, `claude` cho Claude Code) bị budget `block` vượt ngưỡng cứng, xoay vòng phiên đã `manage` **đứng yên chờ** thay vì gửi yêu cầu bàn giao: ở trạng thái `pending` agm không tạo tệp handoff và không `hc.send`; ở `handoff_ready` precheck trả `ProviderBlocked` thì giữ nguyên trạng thái. Mỗi lý do được ghi một lần bằng action `rotation_wait` (không mở thêm hộp thư vì budget đã mở). Dữ liệu quota stale/thiếu không chặn xoay vòng đã `manage`; từ 0.11.0, `[policy].block_on_stale_quota` chỉ chặn template spawn (xem §12). Không có lời gọi kill/interrupt nào; phiên cũ tiếp tục chạy.

Từ **0.8.1**, `agm workflow submit` kiểm `skills:` và `skill_refs:` trong task file trước khi tạo gì: tên phải có trong `agm skills ls`; mục kết thúc bằng `SKILL.md` phải là tệp tồn tại (tuyệt đối hoặc tương đối với repo); `skill://<tên>/…` phải trỏ tới kỹ năng trong danh mục; giá trị bắt đầu bằng `none` bỏ qua cả trường; ID nền tảng khác (ví dụ `superpowers:tdd`) không bị kiểm. Lỗi có dạng `unknown skills: …` hoặc `skill_refs not found: …`.

Từ **0.10.1**, submit kiểm thêm brief theo harness: `skills:` phải là một dòng CSV; `work_type: mechanical` cần `skills:` rỗng; `snc: S/N/C` (0–2) cùng `touches_hotspot:` không được đòi tier cao hơn tier đã gửi (C = 2 hoặc hotspot cần `strong`); `phase:` phải hợp lệ. `files_allowed:` (glob tương đối, cách nhau bằng dấu phẩy) được lưu vào CSDL lúc submit, và gate từ chối diff chạm đường dẫn ngoài danh sách, trừ `.agents/`. Các trường mới đều tùy chọn; bật `[workflow].strict_brief = true` để bắt buộc đủ 12 trường. Lỗi có dạng `brief check failed: …`.

### 11.9. Dừng tiến trình an toàn: pidfd trên Linux và tiến trình `codex app-server` tự mở

Trên Linux, `terminate_plan` mở **pidfd trước** rồi mới so danh tính (start time, tên, cmd, exe) và gửi `SIGKILL` qua pidfd. Nhờ vậy PID bị tái sử dụng giữa lúc kiểm và lúc gửi không bao giờ bị dừng nhầm: `pidfd_open` trả `ESRCH` nghĩa là tiến trình đã chết (bỏ qua); mọi lỗi khác là **không gửi tín hiệu** (fail-closed). `pidfd_send_signal` trả `ESRCH` nghĩa là tiến trình vừa thoát. Windows giữ đường handle-based; Unix khác giữ `process.kill()`. Việc từ chối Claude Code/Codex trong cây tiến trình không đổi.

Khi đọc hạn mức Codex, `fetch_usage` có thể dừng tiến trình `codex app-server --stdio` **do chính lệnh đó mở**, nếu nó treo quá hạn: chỉ sau khi kiểm danh tính chính xác và chỉ qua handle `Child` của mình. Mọi phiên Codex/Claude khác vẫn bị từ chối bởi mọi đường kill.

---

## 12. agm 0.11.x (Đợt 3)

### 12.1. Chặn spawn khi quota stale (`block_on_stale_quota`)

`[policy].block_on_stale_quota` mặc định `false`. Khi bật, budget provider có `--action block` còn chặn spawn template (`agm spawn`, bước workflow và kế nhiệm xoay vòng OpenCode) nếu số liệu hạn mức stale hoặc thiếu. Phạm vi **không** gồm phiên kế nhiệm Claude Code/Codex đã `manage` (`successor_blocked`): lượt chờ này không có hạn, nên chặn vì quota stale có thể kẹt vĩnh viễn. Lý do chặn là chuỗi cố định, không có tuổi hay mốc thời gian, nên một bước workflow đang chờ không ghi `workflow_wait` hay đổi `last_error` mỗi tick. Muốn mở lại: làm tươi hạn mức (`agm quota --refresh`) hoặc tắt khóa.

### 12.2. `agm run ls/show` in JSON khi đi ống

Theo quy tắc chung của agm, `agm run ls` và `agm run show` in JSON khi đầu ra không phải terminal, dù có hay không có `--json`. Các lệnh `run start|finish|cancel|prompt|check` vẫn in text trừ khi đưa `--json`, để `scripts/agm-run.sh` tiếp tục đọc được.

### 12.3. `agm ratchet report`

`agm ratchet report [DIR] [--threshold N] [--json]` đọc các tệp `*.md` ngay trong `DIR` (mặc định `.agents/reviews`, không đệ quy) và gom tag `class:` theo số lần, số `severity: high|critical` và danh sách tệp. Class đạt `count >= threshold` (mặc định `2`, tối thiểu `1`) hoặc có severity cao thì thành ứng viên `[PUSHDOWN]`. Lệnh chỉ đọc tệp, không mở CSDL và không cần Python; JSON khớp từng trường với `templates/ratchet_report.py` của agent-tutorial. Đây là lệnh chính cho vòng lặp ratchet ở [VERIFICATION-LAYERS.md §3](VERIFICATION-LAYERS.md#3-downward-ratchet-gardener-loop--memory-format).

### 12.4. Gate đa ngôn ngữ trong `scripts/agm-run.sh`

Khi chưa đặt `--gates` / `GATE_CMD`, runner nhận diện ngôn ngữ từ tệp đánh dấu ở gốc worktree: `Cargo.toml` → Rust; `pyproject.toml`/`setup.py`/`setup.cfg` → Python; `package.json` → Node; `go.mod` → Go. Mỗi ngôn ngữ có bộ gate riêng, chạy theo thứ tự và dừng ở lỗi đầu tiên:

| Tệp đánh dấu | Ngôn ngữ | Gate |
|---|---|---|
| `Cargo.toml` | rust | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline --no-fail-fast` |
| `pyproject.toml`, `setup.py`, `setup.cfg` | python | luôn `ruff check .` và `ruff format --check .`; `<PY> -m mypy .` khi có `mypy.ini`, `.mypy.ini` hoặc `[tool.mypy]`; `pyright` khi có `pyrightconfig.json` hoặc `[tool.pyright]`; test bằng pytest khi có `pytest.ini`, `conftest.py`, `tests/conftest.py` hoặc `[tool.pytest.ini_options]`, nếu không `<PY> -m unittest discover -s tests` (hoặc không `-s tests` khi không có thư mục `tests/`) |
| `package.json` | node | `<pm> run verify` khi có `scripts.verify`; nếu không `<pm> run lint`, `<pm> run typecheck` (chỉ khi có) và `<pm> test`. `<pm>` là `pnpm` khi có `pnpm-lock.yaml`, `yarn` khi có `yarn.lock`, còn lại `npm` |
| `go.mod` | go | `test -z "$(gofmt -l .)"` (phải không in gì), `go vet ./...`, `go test ./...` |

Node chọn package manager theo lockfile như bảng trên; có `scripts.verify` thì chỉ chạy `verify`, nếu không `lint` và `test` bắt buộc — thiếu một cái thì fail-closed và nêu tên — còn `typecheck` chạy khi có. Không gate nào dùng `--if-present`.

Python luôn chạy `ruff check .` và `ruff format --check .`; thêm `"$PY" -m mypy .` khi có `mypy.ini`, `.mypy.ini` hoặc bảng `[tool.mypy]`, thêm `pyright` khi có `pyrightconfig.json` hoặc `[tool.pyright]`. Test dùng pytest khi có `pytest.ini`, `conftest.py`, `tests/conftest.py` hoặc `[tool.pytest.ini_options]`; nếu không dùng `"$PY" -m unittest discover -s tests` khi có thư mục `tests/`, còn lại `"$PY" -m unittest discover`. `"$PY"` là `AGM_RUN_PYTHON`, rồi `python3`, rồi `python`.

Số test tăng được cộng dồn qua các ngôn ngữ, kể cả tệp test mới chưa track. Không có marker nào mà cũng không có `--gates` thì gate **fail-closed**: ghi `no gates detected (...); pass --gates "CMD"` và lượt chạy thất bại với lý do `gates`. Node chỉ đếm dòng `it(` / `test(`, không đếm `it.only(` / `test.only(`; prompt gửi thợ liệt kê đúng gate đã nhận diện (`gate_summary`) thay vì mặc định Rust. Repo có setup khác vẫn truyền `--gates` / `GATE_CMD`.

### 12.5. Schema v13 và `agm gate run`

CSDL lên **schema v13** với bảng `lane_receipts` (khóa chính `entry`), lưu biên nhận của lane thủ công: `task_id`, `worktree`, `head_sha`, `base_sha`, `gate_cmd`, dấu vân tay cấu hình, `guard_ok`, mã thoát gate và thời điểm. Bảng chỉ được ghi bởi `agm gate run --entry`.

`agm gate run --worktree WT --base REV --gates "CMD" [--shell sh|bash|pwsh|powershell|cmd] [--entry REPO/SLUG] [--task ID]` từ chối worktree bẩn, chạy guard chặn lint-bypass (và tiền tố commit khi `require_commit_prefix` bật cùng `--task`) trên diff từ `--base`, rồi chạy các lệnh gate cách nhau bằng `;`. Mã thoát: **0** khi đạt, **1** khi guard hoặc gate lỗi, **2** khi điều kiện đầu vào sai (worktree bẩn, `--gates` rỗng, entry sai, `--base` không phân giải được hoặc không phải tổ tiên của HEAD). Có thể dùng chính HEAD làm `--base`. Đạt hay lỗi, `--entry` đều ghi đè biên nhận cũ; không có `--entry` thì vẫn chạy guard và gate nhưng không lưu. Nếu gate tự tạo commit hoặc để worktree bẩn, kết quả là lỗi chứ không phải đạt.

Lệnh chỉ dành cho CLI. Lượt chạy headless (có `AGM_RUN_ID`) và terminal có vai trò `worker` đều bị từ chối. `scripts/agm-run.sh` không export `AGM_RUN_ID` cho chính nó.

Guard lint-bypass của workflow và `agm gate run` bảo vệ toàn bộ tệp `.mypy.ini` và `pyrightconfig.json`.

### 12.6. `[branches].require_lane_receipt`

`[branches].require_lane_receipt` mặc định `false`. Khi bật, một mục `ready` **không** có lượt workflow chưa huỷ cần biên nhận lane phủ HEAD; thiếu hoặc biên nhận lỗi/cũ thì `ready` từ chối với `không thể đặt ready: thiếu lane receipt hoặc receipt đã cũ cho {entry} — chạy agm gate run --entry {entry}`. Biên nhận của tổ tiên được chấp nhận khi từ lúc gate đạt chỉ đổi tệp trong `.agents/`, giống quy tắc biên nhận workflow. Mục đã có lượt workflow giữ quy tắc biên nhận workflow; biên nhận lane bị bỏ qua cho mục đó.

### 12.7. `agm-run.sh --entry` và gate qua `agm gate run`

`scripts/agm-run.sh tasks` nhận `--entry REPO/SLUG` (hoặc biến `AGM_RUN_ENTRY`). Sau khi thợ xong và kiểm test tăng, runner commit rồi chạy `agm gate run --worktree "$WT" --base "$head_before" --gates "$(gate_summary)" --shell bash` (thêm `--entry` khi có), ghi đầu ra vào tệp log gate. Gate lỗi thì runner `git reset --soft` về `head_before`, đánh dấu lượt `failed` với lý do `gates` và chuyển model kế tiếp: không còn commit dở, thợ sau thấy lại đúng diff. Vì gate đi qua `agm gate run`, mọi commit của runner đều qua guard lint-bypass; `--entry` lưu biên nhận cho `ready` (xem 12.6). Không nhận diện được gate nào thì vẫn fail-closed và không gọi `agm gate run`.

### 12.8. agm 0.11.2: ngữ cảnh gọn, vòng đời daemon và runner

**Kỹ năng theo phạm vi.** `agm mcp --skills a,b` chỉ phục vụ đúng các tên được liệt kê trên mọi endpoint (`resources/list`, `skill://index.json`, `resources/read`, `prompts/list`, `prompts/get`), thêm `agm-worker-protocol` khi vai trò hiệu lực bị hạn chế. Kỹ năng không được liệt kê trả lỗi y như kỹ năng không tồn tại (fail closed); tên được liệt kê mà không có trong danh mục làm lệnh thoát 2. Không có `--skills` thì hành vi giữ nguyên, kể cả mặc định của `--role worker`.

**Trần kỹ năng trong brief.** `[workflow].max_brief_skills` mặc định `3` và phải `>= 1`. `validate_brief` từ chối dòng `skills:` có nhiều mục hơn trần; `skills: none` và dòng rỗng tính là 0. Giới hạn áp dụng cả khi bật lẫn tắt `strict_brief`; không có trường biện minh.

**Một nguồn cho quy tắc bypass và class review.** Brief của worker và reviewer chỉ mang đúng một câu: Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them. `docs_brief` không còn câu này; skill worker trỏ về gate, skill reviewer trỏ về brief thay vì chép lại danh sách class. `branches::REVIEW_CLASSES` vẫn là nguồn duy nhất.

**Vòng đời daemon.** `agm daemon --bg [--interval N]` chạy daemon tách nền (stdout/stderr vào `daemon.log`), `agm daemon status` cho biết đang chạy hay không kèm pid file cũ, và `agm daemon stop [--timeout 30]` dừng daemon. Tệp trong `AGM_HOME` (mặc định `~/.agmag/`): `daemon.lock` giữ suốt vòng đời daemon, `daemon.pid` JSON `{pid, start_time, started_ms, version}`, `daemon.stop` là yêu cầu dừng, `daemon.log` là đầu ra của `--bg`.

`stop` ghi `daemon.stop`; daemon kiểm tra ở mỗi ranh giới vòng lặp và trước mỗi lần ngủ, kết thúc tick hiện tại, xóa pid file và stop file rồi thoát 0. Hết `--timeout` (mặc định 30 giây) mà khóa vẫn bị giữ thì nó chỉ kill cây tiến trình khi `start_time` trong pid file khớp tiến trình đang sống **và** tên tệp thực thi là `agm`/`agm.exe`; ngược lại từ chối, thoát 1 và không kill gì. Gate đang chạy hành xử như sau Ctrl+C; engine workflow tự phục hồi ở lần khởi động sau. Chỉ một daemon: `--bg` lần hai bị từ chối, `agm daemon` foreground khi daemon nền đang chạy cũng bị từ chối, còn `--replay` không lấy khóa. `stop` và `--bg` chỉ dành cho người dùng tương tác - run headless (`AGM_RUN_ID`) và terminal role `worker` bị từ chối; `status` chỉ đọc, ai cũng dùng được. Pid file cũ do daemon chết để lại được `status` báo là stale và `stop` không kill gì, còn `--bg` vẫn khởi động vì khóa đã trống.

**Runner.** `tasks` và `retake` gọi `gate_summary` một lần trước khi bắt đầu; lỗi thì in thông báo và thoát 1, không tạo run record. Gate lỗi sau khi gate đã commit hoặc làm bẩn cây: runner chạy `git reset -q --hard <runner-commit>` rồi `git reset -q --soft <head_before>` để model sau thấy đúng diff của worker; không bao giờ xóa tệp chưa track.

**Nâng cấp.** Công thức: `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`. Daemon 0.11.1 không có pid file và không giữ `daemon.lock`, nên `agm daemon stop` không thấy nó: dừng tay (Ctrl+C) trước khi cài 0.11.2.

### 12.9. agm 0.11.3: restart daemon, hạn chờ provider và siết restore

**Daemon nhớ interval.** `agm daemon [--interval N]` không còn bắt buộc `--interval`: thứ tự phân giải là `--interval` → `daemon.json` → `10`. Daemon ghi `AGM_HOME/daemon.json` (`{"interval": N}`) nguyên tử ngay sau khi lấy khóa, cả foreground lẫn `--bg`, và `stop` không xóa tệp nên interval sống qua lần dừng. Tệp hỏng hoặc không đọc được in một cảnh báo và dùng 10; `--interval 0` bị từ chối, thoát 2 (`--interval must be >= 1`). `daemon.pid` thêm `interval` (pid file 0.11.2 thiếu trường này vẫn đọc được) và `agm daemon status` hiện interval.

**`agm daemon restart`.** `agm daemon restart [--timeout SECS] [--interval N]` chạy đúng logic `stop` rồi khởi động lại `--bg` bằng tệp thực thi hiện tại với interval đã phân giải. Kết quả `Refused` thoát 1 và không khởi động gì; `Graceful`, `Forced` hay `NotRunning` đều in dòng stop rồi `agm daemon started (pid N, interval Ns, log <path>)`. Dùng khi đổi cấu hình. Lệnh không thay binary đang cài, và cũng bị từ chối cho terminal role `worker` lẫn run headless (`AGM_RUN_ID`).

**Nâng cấp.** Vẫn là `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`; interval nằm trong `daemon.json` nên sống qua lần nâng cấp. Trên Windows, `cargo install --path .` lỗi `os error 5` khi daemon còn chạy, nên phải `agm daemon stop` trước.

**Hạn chờ provider.** `[policy].provider_wait_max_min` mặc định `0` (không hạn, hành vi cũ). Khi bật, lượt chờ provider — rotation tương tác `pending` với `successor_blocked`, precheck `handoff_ready`, và bước workflow `spawning` — quá hạn thì chuyển `needs_attention` với lý do `provider blocked for more than N min: <reason>`. Đồng hồ bắt đầu ở lần chặn đầu tiên trong state/stage hiện tại và bị xóa mỗi lần đổi state/stage; hết hạn chỉ xét khi provider vẫn chặn, nên block được gỡ đúng tick cuối thì lượt chạy tiếp tục. Người dùng mở lại như cũ (`agm workflow resume`, yêu cầu rotation mới), và đồng hồ đã xóa nên không hết hạn ngay. Không kill hay interrupt phiên nguồn.

**Schema v14.** Hai cột mới của schema v14: `rotations.provider_wait_ms` và `task_runs.provider_wait_ms` (INTEGER, mặc định NULL). Bản 0.11.2 vẫn mở được CSDL v14 vì nó chấp nhận `user_version >= 13`.

**Siết restore của runner.** `check_restore_paths` đọc cả ba danh sách git ở dạng NUL-separated (`-z`), nên tên có khoảng trắng và ký tự ngoài ASCII như `thư mục/é x.txt` không lọt qua kiểm tra. Restore bị từ chối khi tệp tracked bị xóa/đổi kiểu nằm dưới một symlink: `tracked path under a symlink at <parent>: <path>`. Runner không bao giờ chạy `git clean`.

### 12.10. agm 0.11.4: tiến trình con im lặng, ẩn quota cũ và bucket agy lạ

**Không còn cửa sổ console.** Trên Windows, mọi tiến trình con `agm` mở — `git`, `hc`, `codex app-server`, `opencode`, `agy` — đều chạy với `CREATE_NO_WINDOW`. Daemon nền (`agm daemon --bg`) không có console, nên trước đây mỗi lần gọi `hc.exe` hay `git.exe` lại bật một cửa sổ mới; từ 0.11.4 thì không. Đầu ra vẫn được đọc qua pipe như cũ, và timeout của gate vẫn kết thúc cả cây tiến trình.

**Ẩn quota đã nghỉ.** `[policy].quota_retire_days` (mặc định `14`, `0` = không bao giờ ẩn) ẩn khỏi `agm quota`, TUI, board và MCP mọi cặp `(provider, cửa sổ)` có dòng mới nhất cũ hơn N ngày. `agm quota` thêm dòng `hidden (no data for more than N days): agy-argon 10080m (seen 16d ago). Remove with: agm quota forget <provider>`; `--json` chỉ bỏ các dòng. Dữ liệu mới làm cặp hiện lại ngay, còn `agm quota forget <provider>` xóa hẳn các dòng, cờ `quota_limited` và cờ `quota_retired_warned` của provider (ví dụ `agy-argon`). Lệnh từ chối khi provider còn budget: `provider agy-argon still has budgets: provider:agy-argon:10080; remove them with agm budget rm <scope> first`, khi provider không có dòng quota nào: `no quota data for provider <p>`, và từ chối run headless hay terminal role `worker`.

**Cảnh báo trong hộp thư.** Mỗi tick, budget `provider:<p>:<w>` trỏ vào cặp quota đã ẩn mở một mục `retired_budget` (không mở trùng khi mục cũ còn mở; sau khi đóng chỉ mở lại khi có dòng mới hơn). Bucket `agy` có id lạ không còn bị gộp vào provider khác: `agy quota bucket "gemini-flash-weekly" (window "weekly") is not recognised; agm ignores it until a release maps it` xuất hiện một lần cho mỗi id, và `agm quota --refresh` liệt kê các id đã bỏ qua.

**Nâng cấp.** Vẫn là `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`; schema giữ nguyên v14.

## 13. AGM 0.12.0 trên Windows và WSL

1. Xác định thư mục dữ liệu theo `AGM_HOME` hoặc mặc định `~/.agmag`. Chạy `agm daemon stop`, đóng các trình khách AGM và xác nhận bằng `agm daemon status`. Giữ lại bản cài cũ.
2. Sao lưu nhất quán `agm.db` bằng SQLite backup và sao chép `providers.toml` nếu có. Tránh sao chép riêng tệp DB khi còn WAL. Kiểm tra bản sao bằng `PRAGMA integrity_check` trước khi nâng cấp.
3. Cài bản mới bằng `cargo install --locked --path .`. Kiểm tra `agm --version`. Lần mở cơ sở dữ liệu đầu tiên tự nâng schema v14 lên v15. Mọi phiên cũ có `sessions.account = 'win'`.
4. Nếu cần WSL, thêm [cấu hình tài khoản](../README_vi.md#10-cấu-hình). Chạy `agm sys --check --json`, `agm scan --days 1`, `agm cost --by account` và `agm quota --account wsl`. Kiểm tra các cảnh báo trong `wsl` ngay cả khi lệnh trả mã 0. Chạy một daemon trên Windows bằng `agm daemon --bg`.
5. Để quay lại, dừng mọi tiến trình AGM, giữ nguyên thư mục đã nâng cấp và khôi phục bản sao cùng cấu hình vào một thư mục sạch. Trỏ `AGM_HOME` tới đó, dùng lại binary cũ và kiểm tra số phiên trước khi bật daemon. Không dùng lại tệp WAL hoặc SHM của bản v15 với bản sao v14. Các phiên phát sinh sau khi sao lưu cần được quét lại.
