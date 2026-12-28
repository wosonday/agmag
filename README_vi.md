<p align="center">
  <img src="docs/media/agmag-hero.svg" alt="agmag — Bảng điều khiển model cho đội agent chạy trong herdr / herdr-core" width="100%">
</p>

# agmag

[English](README.md) · **Tiếng Việt**

**Bảng điều khiển model cho đội agent chạy trong [herdr](https://github.com/yigitkonur/awesome-herdr) / herdr-core.**

`agm` đứng cạnh herdr và hiển thị tập trung:

- **Token & % ngữ cảnh** của Claude Code, Codex, OpenCode, agy/Gemini;
- **Hạn mức gói** còn lại (ChatGPT, Claude) và **thời điểm reset**;
- **Thống kê token** trong 24 giờ / hôm nay / tháng này và biểu đồ **4 tháng** (giờ máy);
- **Hộp thư** báo agent đang dừng chờ bạn;
- **Tin nhắn** trao đổi giữa các agent.

Đồng thời cho phép can thiệp an toàn: giao việc có giới hạn thợ/ngân sách, trả lời agent, dừng Codex/Claude chỉ khi **bạn** ra lệnh, tự xoay vòng thợ OpenCode khi đầy ngữ cảnh và bàn giao phiên mới cho Claude Code/Codex mà không tự kill phiên cũ.

<p align="center">
  <img src="docs/media/agmag-demo.gif" alt="Minh họa agm tui: hạn mức gói, biểu đồ 4 tháng, danh sách terminal, cảnh báo hộp thư và trả lời reply 1 yes" width="100%">
  <br>
  <sub>Luồng vận hành <code>agm tui</code>: hạn mức &amp; thống kê 4 tháng, thợ dừng hỏi ở hộp thư, người dùng gõ <code>reply 1 yes</code> và qua gate — <a href="docs/media/agmag-demo.mp4">xem bản MP4 60 fps</a>.</sub>
</p>

> Nền tảng chính: Windows 11 (hỗ trợ Linux/macOS). Một tệp Rust `agm.exe`, không cần runtime. Phiên bản **0.13.0** — xem [CHANGELOG.md](CHANGELOG.md). Đầu ra lệnh và mã tin nhắn dùng tiếng Anh (`ASSIGN`, `REPORT`, `ERROR`, `QUESTION`, `BLOCKED`, `PASS`, `FAIL`); mã tiếng Việt của agm < 0.9 vẫn được chấp nhận.

---

## Mục lục

1. [Cài đặt](#1-cài-đặt)
2. [Dùng ngay trong 1 phút](#2-dùng-ngay-trong-1-phút)
3. [agm hoạt động thế nào — có phải cài vào từng session không?](#3-agm-hoạt-động-thế-nào)
4. [Chạy nền và bảng điều khiển](#4-chạy-nền-và-bảng-điều-khiển)
5. [Khi nào dùng `hc`, khi nào dùng `agm`](#5-khi-nào-dùng-hc-khi-nào-dùng-agm)
6. [Cho agent dùng agm](#6-cho-agent-dùng-agm)
7. [Tất cả lệnh](#7-tất-cả-lệnh)
8. [Thống kê token theo thời gian](#8-thống-kê-token-theo-thời-gian)
9. [Ngân sách, policy và xoay vòng](#9-ngân-sách-policy-và-xoay-vòng)
10. [Cấu hình](#10-cấu-hình)
11. [An toàn và dữ liệu](#11-an-toàn-và-dữ-liệu)
12. [Giới hạn đã biết](#12-giới-hạn-đã-biết)
13. [Phát triển](#13-phát-triển)

---

## 1. Cài đặt

Cần [Rust](https://rustup.rs) (có `cargo`).

```powershell
git clone <địa chỉ repo này> agmag
cd agmag
cargo install --path .          # chép agm.exe vào ~/.cargo/bin (đã có trong PATH)
agm --version                   # agm 0.13.0
```

<details>
<summary>Ghi chú nâng cấp &amp; migrate CSDL</summary>

> `cargo build --release` **chỉ** tạo `target\release\agm.exe` — gõ `agm` sẽ báo "not recognized". Hãy dùng `cargo install --path .`.
> Mỗi lần cập nhật mã: chạy lại `cargo install --path .`. Mở lại cửa sổ PowerShell nếu vẫn chưa thấy lệnh.

> Trước khi nâng cấp lên 0.10.2 bằng `cargo install`, dừng daemon, TUI, board và mọi `agm mcp`. Khóa thư mục của agm 0.9/0.10.1 không chặn lẫn với khóa tệp mới; không chạy đồng thời bản cũ và mới để ghi.

> Trước khi nâng cấp lên 0.12.0, dừng AGM và [sao lưu dữ liệu](docs/AGM-0.4.0-GUIDE.md#13-agm-0120-trên-windows-và-wsl). Trình tự: `agm daemon stop` → `cargo install --path .` → `agm daemon --bg`. `agm daemon restart` nạp lại cấu hình nhưng không thay binary đang cài. Trên Windows, `cargo install --path .` lỗi `os error 5` khi daemon còn chạy, nên dừng daemon trước. Interval được nhớ trong `daemon.json` và sống qua lần nâng cấp; daemon 0.11.2 không có tệp này nên dùng 10 giây.

Dữ liệu của agm nằm ở `~/.agmag/` (`agm.db`, `providers.toml`). Đổi bằng biến môi trường `AGM_HOME` (các biến khác: xem [mục 10](#10-cấu-hình)).

> CSDL tự migrate ở lần chạy đầu (có rollback nếu lỗi). Bản 0.12.0 nâng lên schema v15 và gán phiên cũ cho tài khoản `win`. Bản 0.11.4 dùng schema v14: `provider_wait_ms` (INTEGER, mặc định NULL) trên `rotations` và `task_runs`, tức đồng hồ chờ provider. Bản 0.11.2 vẫn mở được CSDL v14 vì nó chấp nhận `user_version >= 13`. Schema v13 (0.11.1) thêm bảng `lane_receipts` lưu biên nhận `agm gate run` của lane thủ công; schema v12 (0.10.3) đã thêm `retire_pending`, `gate_sha` mặc định NULL và `review_cap_extra` mặc định `0` vào `task_runs`.

</details>

## 2. Dùng ngay trong 1 phút

Không cần cấu hình gì:

```powershell
agm quota          # hạn mức gói: 5 giờ / 7 ngày, còn bao lâu tới reset
agm ls             # phiên hôm nay: model, token, % ngữ cảnh
agm cost           # tổng token theo model  (--by day | month | source | cwd, --days 7)
agm cost --summary # 24h / hôm nay / tháng này + biểu đồ 4 tháng
agm sys            # RAM / CPU / ổ đĩa đang dùng + phần do từng agent chiếm
```

Ví dụ `agm quota` (dòng cũ hiện `stale · seen <tuổi> ago`, giống TUI):

```
plan    window  left         status                   reset
codex   5h      █████████░   86%                     in 4h38m
codex   7d      █░░░░░░░░░   7%                      in 115h41m
codex   5h      ··········   stale · seen 1d05h ago  reset passed
```

Lần đầu quét log 7 ngày gần nhất; các lần sau chỉ đọc phần mới. Nạp dữ liệu cũ hơn bằng `agm scan --since 2026-08-01` (hoặc để `agm tui` tự backfill).

## 3. agm hoạt động thế nào

**Không cần cài vào từng session.** Cài `agm` một lần cho cả máy; công cụ đọc sẵn log của các agent nên mọi phiên đều được đếm tự động:

<p align="center">
  <img src="docs/media/agmag-architecture.svg" alt="Kiến trúc hoạt động của agm: đọc log dấu vết các agent, sự kiện herdr-core, CSDL SQLite cục bộ, policy và giao diện CLI/TUI/MCP" width="100%">
</p>

| Công cụ | Thiết lập | Xem số liệu ở đâu |
|---|---|---|
| **Claude Code** | Tùy chọn: chạy `agm hook install` một lần để xem % hạn mức 5h/7d và dùng `agm manage` | Thanh trạng thái Claude (`Opus 5.5 · ctx 34% · 5h 76% left · 7d 59% left`) và `agm` |
| **Codex** | Không cần — tự đọc log; hạn mức làm mới mỗi 15 phút qua `codex app-server` hoặc `agm quota --refresh` | `agm quota / ls / tui` |
| **OpenCode** | Không cần — đọc `opencode.db` (chỉ đọc); hạn mức Go làm mới mỗi 15 phút hoặc bằng `agm quota --refresh` | `agm quota / ls / cost / tui` |
| **agy (Gemini)** | Không cần — đọc `transcript.jsonl` + `conversation_summaries.db` (chỉ đọc); hạn mức làm mới mỗi 15 phút qua `agy --print /usage` (0 token) | `agm ls / cost / quota / tui` |

> `agm hook install` thêm `statusLine` vào `~/.claude/settings.json`; nếu đã có sẵn thì lệnh từ chối ghi đè (gọi `agm hook statusline` từ script của bạn).

## 4. Chạy nền và bảng điều khiển

Để theo dõi liên tục (terminal đang chạy, hộp thư, ngân sách, xoay vòng), hãy chạy daemon:

```powershell
agm daemon --bg [--interval N]       # daemon tách nền (in pid & đường dẫn log)
agm daemon status                    # pid, phiên bản, chu kỳ (hoặc báo pid cũ)
agm daemon stop [--timeout 30]       # xin dừng nhẹ nhàng, quá hạn thì dừng cưỡng bức
agm daemon restart [--interval N]    # dừng rồi khởi động lại --bg

# Hoặc chạy trong herdr-core để sống độc lập:
hc run --bg --no-parent --name agm-daemon agm daemon
```

<details>
<summary>Chi tiết vòng đời daemon (<code>daemon.lock</code>, <code>daemon.json</code>, <code>stop</code>, <code>restart</code>)</summary>

`stop` ghi `daemon.stop`; daemon kiểm tra ở mỗi ranh giới vòng lặp và trước mỗi lần ngủ, kết thúc tick hiện tại, xóa tệp pid và stop rồi thoát 0. Hết `--timeout` (mặc định 30 giây) mà khóa vẫn bị giữ thì `stop` chỉ kill cây tiến trình khi `start_time` trong pid file khớp tiến trình đang sống **và** tên tệp thực thi là `agm` hoặc `agm.exe`; ngược lại từ chối, thoát 1 và không kill gì. Gate đang chạy hành xử đúng như sau Ctrl+C: engine workflow tự phục hồi ở lần khởi động sau.

Tệp trong `AGM_HOME` (mặc định `~/.agmag/`): `daemon.lock` (giữ suốt vòng đời daemon), `daemon.pid` (JSON `{pid, start_time, started_ms, version, interval}`), `daemon.stop` (yêu cầu dừng) và `daemon.log` (stdout/stderr của `--bg`). Chỉ một daemon: `--bg` lần hai bị từ chối, `agm daemon` foreground khi daemon nền đang chạy cũng bị từ chối, và `--replay` không lấy khóa. `stop` và `--bg` chỉ dành cho người dùng tương tác - run headless (`AGM_RUN_ID`) và terminal role `worker` bị từ chối; `status` chỉ đọc, ai cũng dùng được. `daemon.pid` cũ do daemon chết để lại được `status` báo là stale và `stop` không kill gì, còn `--bg` vẫn khởi động bình thường vì khóa đã trống.

Từ 0.11.3 interval là tùy chọn và được nhớ:

```powershell
agm daemon --bg                                 # dùng lại daemon.json, không có thì 10 giây
agm daemon restart [--timeout 30] [--interval N] # stop rồi start --bg với interval đã phân giải
```

`daemon.json` trong `AGM_HOME` chứa `{"interval": N}`. Daemon ghi tệp nguyên tử ngay sau khi lấy khóa (cả foreground lẫn `--bg`); `stop` không bao giờ xóa nó. Thứ tự phân giải: `--interval` → `daemon.json` → 10. Tệp hỏng hoặc không đọc được in một cảnh báo ra stderr và dùng 10; `--interval 0` bị từ chối, thoát 2. `daemon.pid` cũng ghi interval (pid file 0.11.2 thiếu trường này vẫn đọc được) và `agm daemon status` hiện nó.

`restart` chạy logic `stop` trước: stop bị từ chối thì thoát 1 và không khởi động gì; còn lại in dòng stop rồi `agm daemon started (pid N, interval Ns, log <path>)`. Như `stop`, lệnh bị từ chối cho terminal role `worker` và run headless (`AGM_RUN_ID`). Nó khởi động tệp thực thi hiện tại nên không thay binary đang cài.

Từ 0.11.4, mọi tiến trình con trên Windows chạy với `CREATE_NO_WINDOW` (`git`, `hc`, `codex app-server`, `opencode`, `agy`). Daemon `--bg` không có console, nên trước đây mỗi lần gọi `hc.exe` hay `git.exe` lại mở một cửa sổ console mới. Đầu ra vẫn được đọc qua pipe, và timeout của gate vẫn kết thúc cả cây tiến trình.

</details>

Rồi mở bảng điều khiển trong một pane của herdr:

```powershell
agm tui
```

<p align="center">
  <img src="docs/media/agmag-tui.svg" alt="agm tui — giao diện Catppuccin Mocha Ratatui: thanh tab trên cùng, Quota, Terminals, Inbox, Messages, dòng lệnh và thanh phím tắt" width="100%">
</p>

Hỗ trợ chuột, chuyển tab (`1`–`9`, `[`/`]`, `Esc`) và phạm vi từng dự án (`cd <dự-án>`) trên cả màn tổng và board.

<details>
<summary>Chi tiết chuột, tab, cột &amp; chế độ xem theo dự án (<code>cd</code>)</summary>

Bảng dự án toàn màn hình cũng hỗ trợ chuột: nhấn để chọn/focus, cuộn để di chuyển, nhấp đúp để mở dự án hoặc điền sẵn lệnh trả lời inbox (không gửi cho đến khi bạn nhấn Enter). Giữ Shift khi kéo để chọn chữ; đặt `AGM_MOUSE=0` để tắt bắt chuột.

Màn tổng cũng dùng chuột như vậy; kéo viền panel để đổi tỉ lệ, nhấp đúp viền hoặc gõ `layout reset` để trở lại tỉ lệ tự động theo nội dung.

Lệnh trong TUI (gõ rồi Enter):

| Lệnh | Việc |
|---|---|
| `reply 1 có` | Trả lời mục 1 của hộp thư (gõ vào terminal liên quan) |
| `done 1` | Đóng mục 1 (không gõ gì vào terminal nào) |
| `send t5 REPORT All tests passed` | Gửi tin có ghi lại |
| `cleanup` · `cleanup 1,2` · `cleanup all` | Liệt kê / chọn phiên đã bàn giao để dọn (phải xác nhận `y`) |
| `interrupt t5` · `kill t5` | Ngắt / dừng (cả hai đều phải gõ thêm `y` xác nhận) |
| `policy off` | Tắt mọi hành động tự động |
| `view` · `view terminals inbox workflows` · `view default` | Xem bố cục hiện tại / chọn tối đa 3 bảng (`quota`, `usage`, `terminals`, `budgets`, `workflows`, `inbox`, `system`); được nhớ cho lần mở sau. RECENT MESSAGES luôn hiện và không tính vào 3 bảng |
| `cd` · `cd agmag` · `cd ..` | Liệt kê dự án / vào một dự án / quay lại chế độ xem toàn cục |
| `show 1` | In đầy đủ mục hộp thư 1 |
| `quit` | Thoát |

Mỗi lệnh vẫn nhận chữ cái đầu làm phím tắt (`r`, `d`, `s`, `c`, `i`, `k`, `p`, `q`). Loại tin cho `send`: `ASSIGN`, `REPORT`, `ERROR`, `QUESTION`, `BLOCKED`, `PASS`, `FAIL` (không phân biệt hoa/thường). Tin được lưu và chuyển đi với mã tiếng Anh; mã tiếng Việt của agm < 0.9 (`GIAO`, `BÁO CÁO`, `LỖI`, `HỎI`, `CHẶN`, `ĐẠT`, `CHƯA ĐẠT`) vẫn được nhận và lưu thành mã tiếng Anh tương ứng.

Cột TERMINALS: chấm `●` tô màu theo trạng thái (xanh lá working, xanh ngọc idle/done, đỏ blocked, vàng đã bàn giao, xám đã thoát), sau đó là tên terminal, rút gọn còn 12 ký tự (không có tên thì hiện địa chỉ; lệnh nhận cả hai). `agent` là CLI, `model`/`effort` lấy từ log phiên đã ghép (Codex `effort`, Claude Code `effort`, variant của OpenCode, hậu tố tên model agy như `-high`), `where` là vị trí trong herdr giống `hc ls` (`MATHY-AI / 1`, `agmag / agm-ceo`); không có thì hiện tên thư mục làm việc. `last msg` là tin gần nhất liên quan tới terminal, ghi bằng tiếng Anh: `→ REPORT` là terminal đã gửi báo cáo, `← ASSIGN` là terminal vừa nhận việc. Màu giống RECENT MESSAGES (xanh ngọc ASSIGN, xanh lá REPORT/PASS, vàng QUESTION, đỏ ERROR/FAIL, đỏ đậm BLOCKED).

Bảng điều khiển in đầy đủ mọi dòng (không cắt theo chiều cao pane); lướt chuột lên để xem phần trên. Mỗi lần vẽ lại sẽ xoá màn hình và lịch sử cuộn trước, nên không có khung cũ bị in lặp; và chỉ vẽ lại khi dữ liệu thay đổi hoặc sau khi bạn gõ lệnh, để lúc đang lướt lên đọc không bị kéo xuống mỗi lần làm mới. Chỉ hiện tối đa 3 bảng tự chọn (mặc định `quota terminals inbox`) cùng RECENT MESSAGES luôn ghim ngay trên thanh lệnh. Bề rộng pane được tự nhận; `COLUMNS` dùng để ghi đè (giới hạn 60–200). Tên, đường dẫn và tin nhắn dài được rút gọn theo bề rộng đó. Unicode được đo theo số cột terminal, không cắt giữa một cụm ký tự; chuỗi điều khiển terminal trong dữ liệu được loại bỏ. Việc rút gọn chỉ ảnh hưởng hiển thị, không đổi tin nhắn đã lưu hay đích thao tác.

`view workflows` thêm bảng WORKFLOWS với các lượt chạy workflow đang hoạt động (đầu việc, tier, số lần thử, trạng thái, terminal và tuổi; dòng đầu của lỗi `needs_attention`/`paused` in ngay bên dưới mỗi lượt) và các lượt chạy headless trong 24 giờ (`run:<id>`, tool, model, trạng thái, tuổi). Bảng gọn ở cả 60 và 110 cột, và có dòng gợi ý khi chưa có lượt chạy nào. Lệnh `run [<id>]` liệt kê các lượt chạy hoặc in prompt cùng tin nhắn của một lượt.

Tin cũ hơn `[tui].messages_max_age_h` (mặc định 72 giờ, `0` = không ẩn) được ẩn sau một dòng thông báo như `2 older than 72h hidden · a: show all`; nhấn `a` trên panel Messages (hoặc gõ `msgs all|recent`) để xem lại. `agm tui --plain` cũng ẩn tin cũ.

### Xem theo dự án (`cd`)

Gõ `cd` để liệt kê dự án: mỗi dòng hiện tên dự án, số agent đang sống, số mục
hộp thư đang mở, và một dòng `(no project)` đếm các mục hộp thư có terminal bị
thiếu hoặc không khớp. `cd <tên>` vào một dự án (không phân biệt hoa/thường,
khớp tiền tố duy nhất; worktree được gộp về repo chính); `cd ..` hoặc `cd /`
quay lại chế độ xem toàn cục. Dấu nhắc hiện phạm vi, ví dụ `agm[agmag]>`.

Chế độ xem dự án chỉ hiện cho dự án đó:

- **Agents** — cây với ký hiệu + chữ trạng thái, `doing:` hoạt động mới nhất từ
  log phiên kèm tuổi, thanh `ctx`, sparkline token 60 phút, và giai đoạn nhánh
  từ `BRANCHES.md`.
- **Inbox** — mỗi mục gói tối đa 4 dòng.
- **Messages** — 20 tin mới nhất, mỗi tin gói tối đa 3 dòng, kèm tuổi.

`show <#>` in đầy đủ một mục hộp thư. `reply`, `done`, và `send` vẫn dùng `#ID`
toàn cục, nên dùng được cả trong lẫn ngoài dự án. Giá trị chưa biết hiện `-`.

TUI hiển thị bằng tiếng Anh có màu sắc ANSI, cảnh báo **đỏ** khi phiên đã bàn giao và phiên kế nhiệm cùng chạy trên một thư mục, và tự backfill các tháng còn thiếu cho thống kê. TUI chỉ mở được bởi **bạn** ở terminal (agent không dùng được).

</details>

## 5. Khi nào dùng `hc`, khi nào dùng `agm`

`hc` thao tác trực tiếp trên terminal; `agm` thêm ghi sổ, kiểm hạn mức và bảo vệ an toàn bên trên `hc`.

| Việc | Dùng |
|---|---|
| Mở agent để tự làm việc cùng | `hc run` (thêm `agm manage` nếu muốn xoay vòng) |
| Xem / gõ trực tiếp vào terminal | `hc attach t5`, `hc read t5` |
| Chạy lệnh shell, test nền | `hc run --bg …`, `hc exec …` |
| Sinh thợ cho một đầu việc | `agm spawn worker-mid --task login-7 -- "…"` |
| Gửi tin cho agent | `agm send w-login-7-1 --type ASSIGN --task login-7 "…"` |
| Trả lời câu hỏi ở hộp thư | `agm reply 1 "có"` (hoặc `r` trong TUI) |
| Dừng agent an toàn | `agm kill t5` (có bảo vệ; `hc kill` thì không) |
| Xem token, hạn mức, hộp thư | `agm quota / ls / cost / inbox / tui` |

- **Điều phối đội agent** (sinh, giao, trả lời, dừng) → `agm`.
- **Thao tác tay trực tiếp** → `hc`.
- **Agent nhắn nhau** → luôn dùng `agm send` (có lưu vết và tới được hộp thư).

Phiên mở bằng `hc run` vẫn được đo token nhưng không có nhãn đầu việc cho ngân sách; dùng `agm spawn` để quản lý đầy đủ hoặc `agm manage <t>` cho phiên Claude Code/Codex mở tay.

## 6. Cho agent dùng agm

> Phân công nội bộ xem [AGM-TEAM.md](docs/AGM-TEAM.md): dùng `opencode/deepseek-v4.1-flash-free` cho `explore`/`worker`/`worker-fast`, `openai/gpt-6.3-astra` cho Codex trực tiếp và [wsl_agent.sh](scripts/wsl_agent.sh) (`codex-impl`) khi ghi trên WSL.

Thêm đoạn này vào `AGENTS.md` (Codex, OpenCode) và `CLAUDE.md` (Claude) của dự án:

```markdown
## Liên lạc qua agmag
- Gửi tin cho agent khác: `agm send <tên-terminal> --type ASSIGN|REPORT|ERROR|QUESTION|BLOCKED|PASS|FAIL --task <ID> "<nội dung ngắn>"`
- Cần người dùng quyết định: `agm send user --type QUESTION --task <ID> "<câu hỏi>"` (vào hộp thư của người dùng)
- Xem hộp thư (Codex quản lý): `agm inbox --json`
- Không dùng `agm kill` với phiên Codex/Claude — chỉ người dùng được làm việc đó.
```

`agm` xác định người gửi qua `HC_TERMINAL_ID` và tự xuất JSON khi đầu ra bị pipe (hoặc có `--json`). Xem chi tiết tại [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md).

### MCP server

`agm mcp` mở giao diện MCP qua stdio (JSON-RPC 2.0; MCP 2025-06-18, 2025-03-26, 2024-11-05):

```bash
# Claude Code
claude mcp add -s user agm -- agm mcp
```

```json
// opencode.json
{"mcp":{"agm":{"type":"local","command":["agm","mcp"]}}}
```

| Tool | Việc |
|---|---|
| `agm_send` | Gửi tin có ghi lại (`to: "parent"` trỏ về terminal điều phối trong lượt chạy) |
| `agm_inbox` | Đọc hộp thư |
| `agm_ps` | Liệt kê terminal của herdr-core |
| `agm_quota` | Đọc hạn mức đã lưu trong SQLite (do `agm daemon` làm mới) |
| `agm_spawn` | Sinh agent (cùng kiểm tra với `agm spawn`) |
| `agm_branch_get` | Đọc một mục trong `BRANCHES.md` (`branches_file` tuyệt đối) |
| `agm_branch_update` | Cập nhật mục `BRANCHES.md` có sẵn (`branches_file` tuyệt đối, có khóa) |
| `agm_approval_check` | Kiểm chỉ đọc xem hành động có được tự duyệt cho lane/task không |
| `agm_workflow_submit` | Gửi lượt chạy workflow (`repo_cwd` tuyệt đối; từ chối role `worker`) |
| `agm_workflow_status` | Liệt kê các lượt đang chạy hoặc một lượt theo `task_id` |

<details>
<summary>Chi tiết MCP resources, vai trò &amp; khóa <code>BRANCHES.md</code></summary>

Ngoài tool, `agm mcp` còn quảng bá capability `resources`: `resources/list` trả `skill://index.json` cùng một mục ngắn cho mỗi kỹ năng đã cấu hình, và `resources/read` đọc `skill://<name>/SKILL.md`, `skill://<name>/references/<file>` cùng chỉ mục. `resources/templates/list` là tĩnh. Kỹ năng lấy từ `[skills] paths` trong `providers.toml` và, khi bật `[skills].builtin`, các kỹ năng built-in `agm-worker-protocol`, `agm-reviewer-protocol`, `agm-branch-ready-protocol`; mọi đường dẫn có `..`, `\`, `:` trong một đoạn hay ký tự lạ/đã mã hoá đều bị từ chối, còn `%XX` trong một đoạn URI được giải mã rồi kiểm lại. Không cần gọi tool nào để tìm và đọc kỹ năng.

`agm mcp` cũng quảng bá `prompts`: `prompts/list` trả một prompt cho mỗi kỹ năng (kể cả built-in) với tham số tùy chọn `request`, và `prompts/get` trả nội dung `SKILL.md` gắn với yêu cầu đó. Prompt chỉ đọc và mở cho mọi vai trò, như `resources/*`.

Tập tool có thể bị hạn chế bằng `agm mcp --role R`. Cờ này và vai trò của terminal được lưu trong `agm.db` được kết hợp, **chọn cái bị hạn chế nhất** (`--role` không bao giờ mở rộng quyền của DB). Các vai trò `worker`, `explore`, `auditor`, `audit` chỉ thấy và gọi được `agm_send`, `agm_quota`, `agm_branch_get` cùng toàn bộ `resources/*` — `agm_spawn`, `agm_branch_update` và `agm_workflow_submit` bị ẩn và từ chối trước khi có tác dụng phụ, chỉ ghi action `mcp_denied`. Thợ thường vì thế có thể mount `agm mcp --role worker` an toàn; profile quản lý/review (BOT-CEO, Copilot, reviewer) mount `agm mcp` để dùng toàn bộ tool.

Người gửi là `HC_TERMINAL_ID` của bên gọi, hoặc `agent` — không bao giờ là `user`. Đối số lạ của tool bị từ chối. `agm mcp` không có tool kill/interrupt/manage/cleanup (cũng không có reply/done); những việc đó chỉ người dùng làm. Cũng không có tool thêm/thu hồi grant approval: chỉ người dùng ở TTY mới làm được.

### BRANCHES.md

`agm branch get <ENTRY> [--file PATH]` in một mục; `agm branch set <ENTRY> <KEY=VALUE>... [--file PATH] [--worktree PATH]` cập nhật mục đó. `--file` mặc định `BRANCHES.md`, tệp này phải có sẵn (agm không tự tạo; hãy tạo trước với một dòng tiêu đề); tool MCP cần đường dẫn tuyệt đối. Mục là khối `### <lane>/<slug>` gồm các dòng `- key: value`.

Khi ghi, agm giữ khóa tệp HĐH tại `<thư mục chứa BRANCHES.md>/.agents/.runtime/locks/branches.lock` (chờ tối đa 30 s, không có TTL hay thu hồi khóa) và ghi bằng tệp tạm + đổi tên. Kernel nhả khóa khi tiến trình thoát hoặc chết; tiến trình tạm dừng vẫn giữ khóa. **Không bao giờ xóa tệp khóa**, kể cả sau khi nhả khóa. Thư mục khóa `branches/` cũ được bỏ qua và giữ nguyên. WSL và Windows không dùng chung khóa trên `/mnt/*`: không cập nhật cùng `BRANCHES.md` từ cả hai đồng thời.

Trạng thái hợp lệ: `wip blocked ready merging merged deployed needs-rebase failed`. Khóa hợp lệ: `status lane tier head base depends_on migration touches_hotspot summary verify review docs registered git`. `status: ready` cần `head` hex 12–40 ký tự, `--worktree`, worktree sạch, HEAD khớp và bằng chứng `review=.agents/reviews/<ID>-<n>.md@<sha>` (token đầu; phía sau được ghi chú tự do): tệp review phải đã commit ở HEAD, nhắc 7 ký tự đầu của `<sha>`, và từ `<sha>` tới HEAD không đổi tệp nào ngoài `.agents/`. Dòng verdict đầu tiên phải là `verdict: PASS` hoặc `verdict: ĐẠT` (cũng nhận `kết luận: ĐẠT`, không phân biệt hoa/thường, nhận tiền tố danh sách/in đậm Markdown). PASS có mục/tiêu đề Blocker hoặc tag `class:` ngoài tập cho phép bị từ chối. Nếu lượt workflow lưu bản ghi PASS cho mục này, đường dẫn và SHA phải khớp `review=`. `[branches].require_verdict = false` tắt kiểm tra verdict, Blocker, tag `class:` và đối chiếu bản ghi review của workflow. Nếu mục gắn với lượt workflow chưa bị huỷ, agm yêu cầu biên nhận gate trong CSDL khớp HEAD. SHA của tổ tiên được chấp nhận nếu diff từ lần gate đạt chỉ có thay đổi trong `.agents/`. Nếu thiếu biên nhận hoặc biên nhận đã cũ, hãy chạy lại gate. Khi `[branches].require_lane_receipt = true`, mục **không** có lượt workflow chưa huỷ cũng cần biên nhận lane từ `agm gate run --entry <ENTRY>` phủ HEAD (cùng quy tắc tổ tiên chỉ đổi `.agents/`); biên nhận lỗi bị coi là bằng chứng cũ. Mục đã có lượt workflow giữ quy tắc biên nhận workflow và bỏ qua biên nhận lane. Đổi `head` hoặc `review` của mục đã `ready` cũng chạy lại guard. Terminal có vai trò `worker` bị từ chối.

Mô hình TLA+: [khóa tệp](docs/tla/BranchesFileLock.tla), [vòng đời workflow](docs/tla/WorkflowLifecycle.tla), [xoay vòng phiên](docs/tla/ManagedRotation.tla). Xem [phát hiện và giới hạn](docs/tla/FINDINGS.md): các phản ví dụ workflow/xoay vòng chỉ được tái hiện bằng test, chưa sửa trong bản này.

</details>

## 7. Tất cả lệnh

| Lệnh | Việc |
|---|---|
| `agm quota [--account <name>] [--refresh]` · `agm quota disable\|enable\|forget <provider>` | Hạn mức theo cửa sổ (`--refresh` làm mới agy/Codex/OpenCode Go; dòng cũ được đánh dấu). `disable`/`enable` bật tắt `[policy].disabled_quota_providers` (giữ lịch sử); `forget` xóa dòng & cờ (bị chặn nếu còn budget provider); cả ba chỉ cho người dùng |
| `agm ls [--days N]` | Các phiên: nguồn, model, token, % ngữ cảnh, cảnh báo |
| `agm cost [--by model\|day\|month\|source\|cwd\|account] [--days N \| --window 24h\|today\|month\|4months] [--summary]` | Tổng token (hàng **SUM**), tóm tắt 24h/hôm nay/tháng + biểu đồ 4 tháng (giờ máy), quy đổi USD theo giá API (`≥ $x`/`?` nếu thiếu giá) và cột `billed (API)` thực trả |
| `agm log <session> [--limit N] [--full]` · `agm log --grep TEXT [--task ID] [--kind KIND] [--limit N] [--json]` | Tóm tắt lượt (`--full`: log gốc Codex/Claude) hoặc tìm `--grep` qua actions, tin nhắn và lỗi workflow (`FTS5` trigram cho từ 3 ký tự, `LIKE` nếu ngắn hơn) |
| `agm scan [--days N \| --since YYYY-MM-DD]` | Quét log Codex/Claude/agy/OpenCode ngay (các lệnh xem tự quét) |
| `agm daemon [--interval 10] [--replay <tệp>]` · `agm daemon --bg [--interval N]` · `agm daemon status` · `agm daemon stop [--timeout 30]` | Giám sát nền (sự kiện hc, quét log, ngân sách, xoay vòng). `--bg`/`status`/`stop` quản vòng đời (chỉ người dùng trừ `status`; `--replay` gỡ lỗi không lấy khóa). Xem [mục 4](#4-chạy-nền-và-bảng-điều-khiển) |
| `agm sys` | Tải máy: CPU từng nhân, RAM/swap, ổ đĩa và cây tiến trình từng agent kèm đánh giá `OK`/`BUSY`/`HIGH LOAD` (`--check` trả `0` hoặc `7` khi bận; `--samples N`, `--json`, `NO_COLOR=1`) |
| `agm tui [--refresh 2]` | Bảng điều khiển (`cpu · ram · disk` trên thanh đầu; `view system` thêm biểu đồ từng nhân) |
| `agm ps [--all]` | Terminal của herdr-core mà agm biết |
| `agm run start\|finish\|ls\|show\|prompt\|cancel\|check [--retake-of ID] [--batch B]` | Bản ghi lượt chạy headless (`agm run show <id>` in prompt & tin nhắn; `ls`/`show` tự xuất JSON khi pipe; điều khiển bởi `scripts/agm-run.sh one\|tasks\|retake`) |
| `agm ratchet report [DIR] [--threshold N] [--json]` | Gom tag `class:` trong `.agents/reviews/*.md` thành ứng viên pushdown (ngưỡng mặc định `2`; không cần CSDL/Python) |
| `agm messages prune --older-than <N>d\|<N>h [--dry-run]` | Xóa tin cũ và mục hộp thư đã xử lý (chỉ người dùng, xác nhận `y`; giữ mục mở/đang chạy) |
| `agm inbox [--all]` · `agm reply <#> <text>` · `agm done <IDS...> [--kind K] [--terminal T] [--source S]` | Xem hộp thư; trả lời câu hỏi của agent; đóng mục |
| `agm send <đích> --type <LOẠI> [--task ID] <tin>` | Gửi tin có ghi lại; đích `user` → hộp thư |
| `agm spawn <template> --task <ID> [--account <name>] [--role worker] [--name …] [--cwd …] [--ignore-health] -- <đối số…>` | Sinh agent (`hc run --bg --outlive-parent`), kiểm `max_workers`, ngân sách và RAM/đĩa (`--ignore-health` chỉ người dùng; lỗi `sh` trên Windows dự phòng thoát mã `3` khi `brief_failed` nhưng terminal vẫn chạy) |
| `agm branch get <ENTRY> \| set <ENTRY> <KEY=VALUE>...` `[--file PATH] [--worktree PATH]` | Đọc / cập nhật nguyên tử một mục `BRANCHES.md` dưới khóa tệp |
| `agm gate run --worktree WT --base REV --gates "CMD" [--shell S] [--entry REPO/SLUG] [--task ID]` | Gate lane thủ công trên worktree sạch (`--base` là tổ tiên của HEAD): chạy guard lint-bypass/tiền tố commit rồi các lệnh `--gates` cách nhau bằng `;`. Có `--entry` thì lưu biên nhận cho `ready` (chỉ CLI, không phải `worker`; mã `0`/`1`/`2`) |
| `agm workflow submit <ID> --repo <PATH> [--task-file PATH] [--gate CMD] [--gate-shell SHELL] [--tier T] [--manager T] [--worktree PATH] [--branch B] [--branch-entry REPO/SLUG] [--base REF] [--review-template T] [--docs-template T]` | Gửi việc cho workflow (daemon tạo worktree/nhánh); kiểm các trường brief (`skills:`, `work_type`, `snc`, `touches_hotspot`, `phase`, `files_allowed`; `--gate-shell` chỉ người dùng; `--branch-entry` cần `update_branches = true`) |
| `agm workflow ls [--all]` · `show <ID> [--json]` · `resume <ID> [--extra-round]` · `cancel <ID>` | Liệt kê (`--all`: cả lượt đã xong), xem chi tiết, tiếp tục lượt `paused`/`needs_attention`, hoặc hủy |
| `agm skills ls [--json]` | Liệt kê kỹ năng đã cấu hình và built-in (`name`, nguồn, mô tả, URI, cảnh báo) |
| `agm skills resolve <CSV> [--json]` | In đường dẫn `SKILL.md` tuyệt đối theo thứ tự (bản built-in ghi vào `AGM_HOME/skills/builtin-0.8.0`) |
| `agm mcp [--role R] [--skills a,b]` | MCP server qua stdio: 10 tool đầy đủ, hoặc 3 tool + `resources/*` cho role hạn chế (xem [MCP server](#mcp-server)) |
| `agm kill <t> [--yes]` · `agm interrupt <t> [--yes]` | Dừng / ngắt — Codex, Claude, app lạ chỉ người dùng và luôn phải gõ `y` |
| `agm manage <t> [--off] [--cmd … \| -- <argv>…]` | Bật/tắt xoay vòng cho phiên Claude Code hoặc Codex mở tay |
| `agm rotate <t> [--yes]` | Xoay vòng ngay: OpenCode (bàn giao + dừng + sinh mới) hoặc Claude/Codex đã `manage` (bàn giao + mở mới, giữ phiên cũ) |
| `agm cleanup [targets…] [--all] [--yes]` | Dọn thủ công các phiên đã bàn giao (luôn phải xác nhận `y/N`) |
| `agm budget set <phạm vi> --soft X --hard Y [--action notify\|interrupt\|kill\|block]` · `ls` · `rm <phạm vi>` | Ngân sách `task:<ID>` (token) hoặc `provider:<tên>:<phút>` (% hạn mức); `block` chỉ cho provider |
| `agm policy on\|off\|status` | Bật/tắt mọi hành động tự động (dừng khẩn) |
| `agm approval add <lane> <task> <action> [--expires-ms MS] [--reason TEXT]` · `ls [--all]` · `revoke <lane> <task> <action>` · `check <action> [--lane L] [--task T]` | Chỉ người dùng `add`/`revoke` quyền ủy nhiệm; `check` chỉ đọc, mã `0` (cho phép), `5` (cần người), `6` (cấm cứng). Merge/push/deploy, billing/quota, kill Claude/Codex, đổi harness và tự mở rộng grant luôn cần người |
| `agm link <t> <session>` | Ghép tay terminal ↔ phiên khi agm chưa chắc |
| `agm ask [--model gemini-pro-orchestrator-argon] [--timeout 300] <câu hỏi>` | Hỏi agy một lần (chỉ đọc, chạy thư mục tạm ngoài repo), ghi token |
| `agm hook install` · `agm hook statusline` | Gắn / chạy hook statusline của Claude Code |

<details>
<summary>Chi tiết workflow, gate &amp; chính sách MCP</summary>

**Quy tắc brief & approval.** `agm workflow submit` kiểm các trường brief tùy chọn: `skills:` (một dòng CSV; `work_type: mechanical` cần rỗng), `snc: S/N/C` (0–2) + `touches_hotspot:` (không vượt tier gửi; `C=2` hoặc hotspot cần `strong`), `phase:`, và `files_allowed:` (glob tương đối, gate chặn sửa ngoài `.agents/`). Bật `[workflow].strict_brief = true` để bắt buộc đủ 12 trường. `agm approval add` yêu cầu `--expires-ms` ở tương lai và ghi đè grant cũ cùng lane/task/action; action không phân biệt hoa/thường.

Guard lint-bypass của workflow và `agm gate run` bảo vệ toàn bộ tệp `.mypy.ini` và `pyrightconfig.json`.

Cờ chung: `--json` (mặc định khi đầu ra không phải terminal).

**Kỹ năng theo phạm vi (0.11.2).** `agm mcp --skills a,b` chỉ phục vụ đúng các tên đó trên mọi endpoint (`resources/list`, `skill://index.json`, `resources/read`, `prompts/list`, `prompts/get`), thêm `agm-worker-protocol` khi vai trò hiệu lực bị hạn chế. Kỹ năng không được liệt kê trả lỗi y như kỹ năng không tồn tại (fail closed); tên được liệt kê mà không có trong danh mục làm lệnh thoát 2; không có cờ thì hành vi giữ nguyên.

**Trần kỹ năng trong brief (0.11.2).** `[workflow].max_brief_skills` (mặc định 3, phải >= 1) khiến `validate_brief` từ chối dòng `skills:` có nhiều mục hơn; `skills: none` và dòng rỗng tính là 0. Giới hạn áp dụng cả khi bật lẫn tắt `strict_brief`, không có trường biện minh.

**Một câu bypass duy nhất (0.11.2).** Brief của worker và reviewer mang đúng một câu: Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them. Brief docs không còn câu này, skill worker trỏ về gate, và skill reviewer trỏ về brief thay vì chép lại danh sách class review.

Từ 0.11.0, `agm run ls` và `agm run show` theo quy tắc đó: in JSON khi đầu ra không phải terminal, dù có hay không có `--json`. `run start`, `finish`, `cancel`, `prompt` và `check` vẫn in text trừ khi đưa `--json` để `scripts/agm-run.sh` đọc được.

**Báo cáo ratchet (0.11.0).** `agm ratchet report [DIR] [--threshold N] [--json]` quét các tệp `*.md` ngay trong `DIR` (mặc định `.agents/reviews`) và báo mỗi tag `class:` kèm số lần, số lần `severity: high|critical` và danh sách tệp review. Một class thành ứng viên pushdown khi `count >= threshold` (mặc định 2) hoặc có `severity: high`/`critical`. Lệnh chỉ đọc tệp — không dùng CSDL, không cần Python — và JSON khớp từng trường với `ratchet_report.py`. Dùng cho vòng lặp ratchet ở [VERIFICATION-LAYERS.md §3](docs/VERIFICATION-LAYERS.md#3-downward-ratchet-gardener-loop--memory-format).

**Khôi phục workflow (0.10.3).** `agm workflow resume <ID> --extra-round` cấp thêm đúng một vòng khi lượt chạy dừng vì hết vòng review; thiếu cờ thì từ chối tiếp tục. Lý do `needs_attention` khác vẫn tiếp tục không cần cờ (có truyền thì bỏ qua). `needs_attention` luôn là điểm dừng chờ người dùng, không tự tiếp tục.

`ready` luôn cần gate tại HEAD hoặc diff chỉ trong `.agents/` kể từ lần gate cuối. Biên nhận xuất tại `.agents/.runtime/audit/<ID>.json` ghi `gate_sha` (commit thực sự chạy gate) và `head_sha` (HEAD hiện tại); khi khác nhau, thêm `gate_scope: .agents/-only diff`. Thiếu bằng chứng gate hoặc lỗi Git thì chạy lại gate. `[workflow].regate_after_docs` đã deprecated và không còn tác dụng từ 0.10.3; giữ khóa để cấu hình cũ vẫn nạp được, kể cả giá trị `false`.

Ý định thu hồi terminal của bước được lưu bền vững qua lần khởi động lại daemon. Reviewer Claude Code/Codex còn chạy không bao giờ bị kill/interrupt: workflow mở hộp thư `retire_manual` để người dùng xử lý. Thu hồi OpenCode tự động thất bại cũng mở mục này; tắt `retire_workers` thì chủ động giữ các terminal.

</details>

## 8. Thống kê token theo thời gian

Mọi mốc thời gian tính theo **giờ máy** (múi giờ địa phương), không phải UTC.

```powershell
agm cost --summary              # bảng 24h / Hôm nay / Tháng này + bar chart 4 tháng gần nhất
agm cost --by month             # tổng theo tháng
agm cost --window today --by source
agm scan --since 2026-08-01     # backfill log cũ (TUI tự làm việc này cho các tháng còn thiếu)
```

**Bảng giá.** Giá niêm yết dựng sẵn nằm ở `assets/prices.toml` (giá API cơ bản ngày 2026-11-20). Tên `provider/id` của OpenCode, id kèm ngày và hậu tố agy (`-high`) tự khớp; model `-free` tính `$0`. Ghi đè hoặc thêm trong `~/.agmag/providers.toml`:

```toml
[models."codex-auto-review"]
provider = "codex"
price = { input = 2.0, output = 10.0, cache_read = 0.1, cache_write = 2.5 }   # USD / 1M tokens
```

- `stats_months` trong `providers.toml` đặt số tháng thống kê/backfill (mặc định 4 tháng dương lịch).
- Khoảng thời gian quét thiếu được đánh dấu kèm gợi ý `agm scan --since …`.
- USD chỉ tính cho model `billing = "api"` có giá khai báo; thiếu giá hiện `?`.

## 9. Ngân sách, policy và xoay vòng

**Ngân sách** (daemon kiểm mỗi chu kỳ):

```powershell
agm budget set task:login-7 --soft 2000000 --hard 5000000              # token cho một đầu việc
agm budget set provider:codex:10080 --soft 80 --hard 95                 # % ĐÃ DÙNG của hạn mức tuần (10080 phút); TUI/quota hiển thị phần còn lại
agm budget set task:login-7 --soft 2000000 --hard 5000000 --action kill # vượt cứng → dừng thợ OpenCode của việc đó
agm budget set provider:codex:10080 --soft 80 --hard 95 --action block    # vượt cứng → từ chối spawn template ánh xạ tới codex
```

- Vượt **mềm** → cảnh báo hộp thư (và tin cho terminal `manager` nếu có).
- Vượt **cứng** → hộp thư + hành động (mặc định `notify`); chặn `agm spawn` của đầu việc đó.
- `--action block` (chỉ phạm vi provider) từ chối spawn template ánh xạ qua `[templates.<name>].provider` trên CLI, MCP, xoay vòng và workflow (workflow chờ). Bật `[policy].block_on_stale_quota = true` (0.11.0+) để chặn cả khi quota cũ/thiếu; không bao giờ kill Codex/Claude.
- Mỗi mức báo **một lần**; đóng mục hộp thư không làm kích hoạt lại.

<details>
<summary>Chi tiết quota nghỉ, tạm ẩn provider &amp; cơ chế xoay vòng</summary>

**Ghi chú chặn quota cũ (0.11.0).** Lý do chặn là chuỗi cố định (không chứa tuổi hay mốc thời gian) để workflow đang chờ không ghi lại lỗi mỗi tick. Phiên kế nhiệm Claude Code/Codex đã `manage` được miễn chặn quota stale để tránh treo vô hạn khi không có deadline. Làm tươi hạn mức hoặc tắt `block_on_stale_quota` để mở lại.

**Quota đã nghỉ (0.11.4).** `[policy].quota_retire_days` (mặc định `14`, `0` = không bao giờ ẩn) ẩn khỏi `agm quota`, TUI, board và MCP mọi cặp `(provider, cửa sổ)` có dòng mới nhất cũ hơn N ngày; `--json` chỉ bỏ các dòng. Đầu ra text thêm dòng `hidden (no data for more than 14 days): agy-argon 10080m (seen 16d ago). Remove with: agm quota forget <provider>`. Dữ liệu mới làm cặp hiện lại ngay. Mỗi tick, budget `provider:<p>:<w>` trỏ vào cặp đã ẩn mở một mục `retired_budget` (không mở trùng khi mục cũ còn mở; sau khi đóng chỉ mở lại khi có dòng mới hơn), và một id bucket agy lạ mở một mục `agy_bucket`: `agy quota bucket "<id>" (window "<w>") is not recognised; agm ignores it until a release maps it`. `agm quota --refresh` cũng liệt kê các id đã bỏ qua.

**Tạm ẩn và bật lại quota theo provider (0.13.0).** Dùng `agm quota disable <provider>` và `agm quota enable <provider>` (lưu tại `[policy].disabled_quota_providers`, mặc định `[]`; hỗ trợ tên chính xác `codex`, `codex@<account>` và `opencode-go`) khi tạm ngừng thuê bao:

- **Tắt provider (`disabled_quota_providers`):** ẩn mọi cửa sổ của provider khỏi CLI, JSON, TUI, Board, MCP và chú thích quota nghỉ ở lần cập nhật kế tiếp, đồng thời ngừng truy vấn chủ động từ daemon và `quota --refresh`. Quét phiên, token, chi phí, nhập mẫu thụ động từ log, cờ `quota_limited`, dữ liệu SQLite và chính sách chặn ngân sách/xoay vòng vẫn giữ nguyên. Khi bật lại qua CLI, chỉ kiểm tra một lần đúng nguồn đó (kể cả khi chu kỳ poll bằng `0`).
- **Đặt chu kỳ bằng `0` (`*_quota_poll_min = 0`):** chỉ tắt lịch tự động trong daemon; các dòng vẫn hiển thị và `agm quota --refresh` thủ công vẫn truy vấn được.
- **Tự ẩn theo tuổi (`quota_retire_days`):** chỉ tự ẩn các cặp đã quá N ngày không có mẫu mới, không tắt truy vấn chủ động.
- **Xóa vĩnh viễn (`agm quota forget <provider>`):** xóa toàn bộ dòng hạn mức và cờ trong SQLite (phải gỡ budget trước).

**Xoay vòng thợ OpenCode** (thợ = sinh bằng `agm spawn` với `--role worker`):

1. Ngữ cảnh ≥ `ctx_warn` (50%) → cảnh báo trong hộp thư.
2. Ngữ cảnh ≥ `ctx_rotate` (70%) và thợ đang rảnh → agm yêu cầu ghi bàn giao vào `.agents/log/<ID>.md` và commit.
3. Khi thợ xong lượt: agm kiểm **worktree sạch** và **có commit mới chạm tệp đó**, kiểm luôn điều kiện mở phiên mới → dừng phiên cũ → mở phiên mới **cùng template/model/thư mục** với nhiệm vụ "đọc tasks/log/git log rồi làm tiếp".
4. Chưa bàn giao xong thì chờ; quá `handoff_timeout_min` → báo hộp thư, **giữ nguyên phiên cũ**. Thất bại rồi thì không tự thử lại — dùng `agm rotate <t>`.

**Xoay vòng phiên Claude Code & Codex (không bao giờ tự kill phiên cũ):**

1. Phiên mở tay cần bật quản lý một lần qua `agm manage <t>` — chỉ **bạn** bật được. agm lưu `launch_spec` (lệnh khởi chạy đã lọc an toàn theo app; có thể chỉ định bằng `--cmd "…"` hoặc `-- <argv>…`). Claude yêu cầu đã cài `agm hook install`. Tắt bằng `agm manage <t> --off`.
2. Khi đạt `interactive_ctx_rotate` (mặc định 50%; cảnh báo ở `interactive_ctx_warn`, 40%) và rảnh (`idle` hoặc `done`), agm yêu cầu ghi bàn giao vào `.agents/handoff/<id>-<ts>.md` với marker cuối `<!-- agm:handoff-done -->`. agm tự thêm `.agents/handoff/` vào `info/exclude` của repo (hỗ trợ cả git worktree), không ép commit WIP.
3. Khi tệp bàn giao hợp lệ, agm mở phiên mới đọc tệp đó rồi **chờ bạn** gõ tiếp; phiên cũ giữ nguyên ở trạng thái `[HANDED OFF]` để bạn kiểm tra và dọn thủ công bằng `agm cleanup` (hoặc `c` trong TUI). Đây là quy ước điều phối (không khóa ghi cấp hệ điều hành trên phiên cũ) — tránh sửa trùng trên cả hai cửa sổ; TUI cảnh báo đỏ khi cả hai cùng chạy một thư mục.

`agm policy off` tắt toàn bộ hành động tự động (vẫn chạy được cả khi `providers.toml` hỏng).

Từ 0.10.3, khởi tạo xoay vòng là nguyên tử: mỗi terminal nguồn chỉ có một lượt đang hoạt động. Nguồn bận khiến lượt còn `pending` quá `handoff_timeout_min` sẽ nhận một cảnh báo hộp thư `waiting_idle` cho mỗi lượt, không đổi trạng thái, gửi, dừng hay sinh phiên. `cancelled` là kết quả kết thúc hợp lệ.

`[policy].spawn_wait_max_min` mặc định `30` phút (tối thiểu `1`). Spawn kế nhiệm bị chặn do tải máy quá hạn chuyển `needs_attention`, giữ nguyên phiên nguồn, không kill/interrupt. OpenCode tính hạn `handoff_timeout_min + spawn_wait_max_min` từ lúc yêu cầu; Claude/Codex tính `spawn_wait_max_min` từ mốc bàn giao. Chặn provider là trường hợp riêng: lượt tương tác rảnh còn `pending` hoặc bị chặn provider ở `handoff_ready` vẫn có thể chờ không có hạn này. Tiến triển giả định agent cuối cùng sẽ rảnh và chặn provider sẽ được gỡ.

`[policy].provider_wait_max_min` mặc định `0` (không hạn, hành vi cũ). Khi bật, rotation tương tác còn `pending` (`successor_blocked`), precheck `handoff_ready` và bước workflow `spawning` quá hạn chuyển `needs_attention` với lý do `provider blocked for more than N min: <reason>`. Đồng hồ bắt đầu ở lần chặn đầu trong state/stage hiện tại và bị xóa mỗi lần đổi state/stage, nên block được gỡ đúng lúc thì lượt chạy tiếp tục; chờ bận và chờ slot thợ trong cùng state vẫn tính. Mở lại như cũ (`agm workflow resume`, yêu cầu rotation mới) — đồng hồ đã xóa nên không hết hạn ngay tick đầu. Không bao giờ kill hay interrupt phiên nguồn.

</details>

## 10. Cấu hình

### Dùng AGM trên Windows với WSL

Để đọc thêm phiên Agy và Codex từ Ubuntu-D, thêm khối này vào `~/.agmag/providers.toml` trên Windows rồi khởi động lại daemon:

```toml
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
tools = ["agy", "codex"]
```

```powershell
agm sys --check --json
agm scan --days 1
agm ls --json
agm ps --json
agm cost --by account --days 7
agm quota --account wsl --refresh
agm spawn codex --account wsl --task review --cwd D:\Project\agmag
```

<details>
<summary>Tham chiếu đầy đủ <code>providers.toml</code> &amp; cấu hình WSL</summary>

`agm ls` và `agm ps` có trường `account` ở cả dạng bảng và JSON. Dashboard thêm cột `acct` khi có terminal ngoài tài khoản mặc định. Lọc quota chỉ quét và làm mới tài khoản được chọn. Dùng tên provider đầy đủ cho `quota forget`. Khi có cấu hình WSL, `sys --check --json` thêm mảng `wsl` gồm distro, home, đường dẫn công cụ, thư mục log và cảnh báo. Riêng cảnh báo WSL không làm lệnh trả mã 7 báo máy bận.

AGM tự tìm thư mục home, kể cả dữ liệu Agy cài qua Snap. Có thể đặt `home`, `agy_dir` (thư mục chứa `brain`) và `codex_dir` (thư mục sessions). Mỗi tài khoản cần thư mục log riêng. Quét hoặc làm mới hạn mức có thể khởi động distro. Schema v15 gán phiên cũ cho `win`. Nên dùng cùng một bản AGM cho CLI và daemon.

`--account` ưu tiên hơn `account` trong `[templates.<tên>]`. Mặc định là `win`. Với template có `provider = "codex"`, ngân sách tuần của WSL dùng `provider:codex@wsl:10080`, còn Windows dùng `provider:codex:10080`. Giới hạn `max_workers` áp dụng chung.

`~/.agmag/providers.toml` (không có tệp → dùng mặc định trong [assets/providers.default.toml](assets/providers.default.toml)):

```toml
[providers.codex]
billing = "subscription"        # gói tháng: đo bằng % hạn mức; USD chỉ là giá trị theo bảng giá, không phải tiền trả
[providers.claude]
billing = "subscription"
[providers.openrouter]
billing = "api"                 # trả theo token: USD này là tiền thực trả (cột `billed (API)`)

[models."gpt-6.3-astra"]
provider = "codex"              # Codex CLI dùng hạn mức ChatGPT
context_window = 475000
[models."some-api-model"]
provider = "openrouter"
price = { input = 3.0, cache_read = 0.3, cache_write = 3.75, output = 15.0 }   # USD / 1 triệu token

[aliases]
"opus" = "claude-opus-5-5"

[tui]
messages_max_age_h = 72         # ẩn tin cũ hơn số giờ này trong TUI; 0 = không ẩn

[policy]
max_workers = 3                 # số thợ chạy cùng lúc tối đa
manager = "codex-mgr"           # terminal nhận cảnh báo ngân sách; bỏ trống = chỉ hộp thư
ctx_warn = 50                   # % ngữ cảnh: cảnh báo (thợ OpenCode và app khác)
ctx_rotate = 70                 # % ngữ cảnh: xoay vòng phiên (thợ OpenCode và app khác)
interactive_ctx_warn = 40       # % ngữ cảnh: cảnh báo, phiên Claude Code/Codex
interactive_ctx_rotate = 50     # % ngữ cảnh: xoay vòng, phiên Claude Code/Codex
handoff_timeout_min = 10
spawn_wait_max_min = 30          # phút chờ spawn kế nhiệm bị chặn do tải máy (>= 1)
provider_wait_max_min = 0        # hạn chờ provider tính bằng phút; 0 = không hạn
link_timeout_min = 5
stats_months = 4                # số tháng dương lịch gần nhất cho thống kê & backfill
agy_quota_poll_min = 15         # phút giữa hai lần đọc hạn mức agy (`agy --print /usage`); 0 = tắt
codex_quota_poll_min = 15       # phút giữa hai lần đọc hạn mức Codex (`codex app-server`); 0 = tắt
quota_stale_min = 60            # phút coi dữ liệu hạn mức là cũ/stale (cũng stale nếu có usage mới cùng gói sau đó)
quota_retire_days = 14          # ẩn cặp (provider, cửa sổ) không có dữ liệu quá N ngày; 0 = không bao giờ ẩn
disabled_quota_providers = []   # danh sách tên provider chính xác cần tạm ẩn và ngừng poll/refresh (vd ["opencode-go", "codex@wsl"])
block_on_stale_quota = false    # 0.11.0+: cũng chặn spawn template khi quota stale/thiếu với budget provider `block`
spawn_max_ram_pct = 95          # % RAM đã dùng thì chặn spawn; bỏ dòng này (None) = tắt (1..=100)
spawn_warn_cpu_pct = 95         # % CPU trung bình thì chỉ cảnh báo, không chặn; bỏ dòng này (None) = tắt
spawn_cpu_samples = 5           # số lần đo CPU lấy trung bình cho cảnh báo (1..=30)
spawn_cpu_interval_ms = 1000    # ms giữa hai lần đo CPU (bị ép lên chu kỳ tối thiểu của sysinfo)
# spawn_min_free_disk_gb = 5    # GB trống tối thiểu trên mỗi ổ thì chặn spawn; không có (None) = tắt

[branches]
require_verdict = true            # kiểm verdict và đối chiếu bản ghi review của workflow nếu có
require_lane_receipt = false     # mục không có workflow cũng cần biên nhận agm gate run đạt

[workflow]
fast_template = "worker-fast"      # tier → template của hc
mid_template = "worker-mid"
strong_template = "worker-strong"
reviewer_template = "reviewer"     # "" = không có bước review
docs_template = ""                 # "" = không có bước docs (mặc định)
default_gate = ""                  # "" = không có; dùng khi chưa cung cấp lệnh gate
gate_allow = []                    # các lệnh gate đầy đủ bổ sung mà agent được phép gửi
block_lint_bypass = true           # kiểm chỉ thị bỏ qua lint, cấu hình lint/CI và đường dẫn được bảo vệ trước khi chạy gate
require_commit_prefix = false      # khi bật block_lint_bypass, yêu cầu <ID task>: và miễn commit chỉ sửa tệp trong .agents/
strict_brief = false               # bắt buộc đủ 12 trường brief của harness khi submit
max_brief_skills = 3               # trần cho dòng `skills:` của brief (>= 1; none/rỗng = 0)
retire_workers = true
max_review_rounds = 2              # số verdict CHƯA ĐẠT trước needs_attention (>= 1)
stage_timeout_min = 120            # working / reviewing / docs_updating (>= 1)
gate_timeout_min = 30              # một lần chạy gate (>= 1)
worktree_root = ""                 # "" = <thư mục cha của repo>/<tên repo>.wt
gate_shell = ""                    # "" = shell nền tảng; cmd, pwsh, powershell, sh hoặc bash
regate_after_docs = true           # deprecated từ 0.10.3; không tác dụng, giữ cho cấu hình cũ
update_branches = false            # cập nhật mục BRANCHES.md khi lượt chạy ready
auto_resume = "off"                # "off" hoặc "answered": tự tiếp tục lượt paused sau khi có trả lời

[skills]
paths = []                         # thư mục gốc kỹ năng; mỗi con trực tiếp có SKILL.md là một kỹ năng
builtin = true                     # thêm các kỹ năng giao thức built-in agm-*

[templates."worker-mid"]
provider = "codex"                 # tên provider hạn mức (như trong `agm quota`); cho phép budget provider `block`
```

Kỹ năng từ `[skills] paths` được phục vụ qua MCP dưới dạng `skill://` resource, và cũng có thể liệt kê bằng `agm skills ls|resolve`. Đường dẫn tương đối hoặc không tồn tại bị bỏ qua kèm cảnh báo; tên kỹ năng lấy từ `name` trong front matter hoặc tên thư mục. `[skills].builtin` (mặc định bật) thêm `agm-worker-protocol`, `agm-reviewer-protocol` và `agm-branch-ready-protocol`; kỹ năng trên đĩa trùng tên bị che khuất kèm cảnh báo, và `agm skills resolve` ghi bản built-in vào `AGM_HOME/skills/builtin-0.8.0`. `[templates."<name>"] provider` là ánh xạ rõ ràng — agm không suy từ `command:` của template.

Khi gửi workflow qua MCP hoặc từ CLI với tư cách agent, toàn bộ lệnh gate phải khớp với
`default_gate` hoặc một mục trong `gate_allow` sau khi chuẩn hóa khoảng trắng. Workflow chạy
lệnh theo đúng cấu hình. Người dùng ở terminal tương tác có thể gửi lệnh gate riêng.

Model chưa khai giá hoặc cửa sổ → agm hiện `?`, không bịa số 0.

**Cửa sổ ngữ cảnh OpenCode.** Với model OpenCode, mục `[models."<providerID/id>"]` (hoặc `[models."<id>"]`) trong `providers.toml` luôn thắng; nếu không có, agm đọc giới hạn từ danh mục model của OpenCode (`opencode api GET /api/model`, cache trong tiến trình). Không đoán số, nên model chưa biết vẫn hiện `?`. Phiên OpenCode có tổng token bằng 0 (tin nhắn assistant lỗi/rỗng) không còn bị gắn `unknown format?`.

</details>

**Biến môi trường** (tùy chọn):

| Biến | Mặc định | Ý nghĩa |
|---|---|---|
| `AGM_HOME` | `~/.agmag` | Nơi lưu `agm.db`, `providers.toml` |
| `AGM_CODEX_DIR` · `AGM_CLAUDE_DIR` | `~/.codex/sessions` · `~/.claude/projects` | Nơi đọc log Codex / Claude Code |
| `AGM_OPENCODE_DB` | `~/.local/share/opencode/opencode.db` | CSDL OpenCode |
| `AGM_AGY_DIR` | `~/.gemini/antigravity-cli` | Thư mục gốc của Antigravity CLI |
| `AGM_CLAUDE_HOME` | `~` | Thư mục home chứa `.claude/settings.json` (kiểm hook khi `manage`) |
| `AGM_HC_BIN` · `AGM_AGY_BIN` | `hc` · `agy` | Đường dẫn tệp chạy `hc` / `agy` |

## 11. An toàn và dữ liệu

**Quy tắc dừng agent**

- **Codex và Claude không bao giờ bị dừng tự động** (kể cả khi xoay vòng). Policy và agent chỉ dừng được terminal mà `hc get` xác nhận là OpenCode; app chưa rõ bị từ chối và chuyển vào hộp thư.
- Không chắc chắn thì coi người gọi là *agent* (`HC_TERMINAL_ID` không đọc được, app agent hoặc không có TTY).
- Dừng Codex/Claude luôn phải gõ `y` tại TTY (`--yes` không có tác dụng); `agm manage` và `agm cleanup` cũng chỉ người dùng và cần xác nhận.
- Engine workflow chỉ dừng thợ OpenCode qua ủy quyền `agm kill` (người gọi `agm-workflow`), không gọi `hc kill`.

**Dữ liệu**

- Log và CSDL (`transcript.jsonl`, `conversation_summaries.db`, `opencode.db`) được mở `READ_ONLY`; chỉ đọc bảng phiên/tin nhắn, không đọc thông tin đăng nhập.
- Ngoài `~/.agmag/`, `agm` chỉ ghi tại: `BRANCHES.md` và `.agents/.runtime/locks/branches.lock`, `~/.claude/settings.json` (`statusLine` khi chạy `agm hook install`), dòng `.agents/handoff/` trong `info/exclude` (khi xoay vòng phiên đã `manage`), thư mục tạm `agmag-ask` và worktree + `.agents/tasks/<id>.md` của `agm workflow`.
- Mọi dữ liệu nằm cục bộ tại `~/.agmag/agm.db` (token, hạn mức, tóm tắt ≤ 200 ký tự, tin nhắn, hộp thư, hành động). Không gửi ra ngoài.

## 12. Giới hạn đã biết

- Phiên trong HERDR APP chỉ được đo qua log; chỉ terminal **herdr-core** mới can thiệp được.
- Token agy ngoài `antigravity-cli` (ví dụ IDE không ghi `transcript.jsonl`) chỉ đo được qua `agm ask`.
- Hạn mức ChatGPT do OpenCode dùng chỉ thấy gián tiếp qua bản ghi `rate_limits` tiếp theo của Codex.
- Ngân sách `block` theo provider chỉ chặn template đã ánh xạ qua `[templates.<name>].provider`; template chưa ánh xạ chỉ cảnh báo.
- `agm sys` ghép agent theo tên tiến trình (đếm toàn máy, không chỉ herdr); tiến trình con cộng về agent tổ tiên gần nhất (`1 GB = 1024³ B`).
- Bàn giao Claude/Codex là quy ước điều phối, không có khóa ghi cấp HĐH trên phiên cũ.
- Về lý thuyết, agent có TTY tự xóa `HC_TERMINAL_ID` và gõ `y` vẫn được coi là người dùng.

## 13. Phát triển

CI chạy trên GitHub Actions (Linux & Windows): `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` và `cargo test --locked --no-fail-fast`; job harness trên Linux chạy `python scripts/lint_harness.py` và các bộ pytest markdown/routing.

<details>
<summary>Tự nhận diện gate &amp; cơ chế runner (<code>agm-run.sh</code>)</summary>

Từ 0.11.1, `scripts/agm-run.sh` tự chọn gate theo tệp đánh dấu ở gốc worktree khi chưa đặt `--gates` / `GATE_CMD`:

| Tệp đánh dấu | Ngôn ngữ | Gate |
|---|---|---|
| `Cargo.toml` | rust | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --offline --no-fail-fast` |
| `pyproject.toml`, `setup.py`, `setup.cfg` | python | luôn `ruff check .` và `ruff format --check .`; `<PY> -m mypy .` khi có `mypy.ini`, `.mypy.ini` hoặc `[tool.mypy]`; `pyright` khi có `pyrightconfig.json` hoặc `[tool.pyright]`; test bằng pytest khi có `pytest.ini`, `conftest.py`, `tests/conftest.py` hoặc `[tool.pytest.ini_options]`, nếu không `<PY> -m unittest discover -s tests` (hoặc không `-s tests` khi không có thư mục `tests/`) |
| `package.json` | node | `<pm> run verify` khi có `scripts.verify`; nếu không `<pm> run lint`, `<pm> run typecheck` (chỉ khi có) và `<pm> test`. `<pm>` là `pnpm` khi có `pnpm-lock.yaml`, `yarn` khi có `yarn.lock`, còn lại `npm` |
| `go.mod` | go | `test -z "$(gofmt -l .)"` (phải không in gì), `go vet ./...`, `go test ./...` |

`<PY>` là `AGM_RUN_PYTHON`, rồi `python3`, rồi `python`. Mọi ngôn ngữ được nhận diện chạy theo thứ tự trên; lỗi đầu tiên dừng lượt và không giữ lại commit. Số test tăng được cộng dồn qua các ngôn ngữ. Không có marker mà cũng không có `--gates` thì gate **fail-closed**, báo `no gates detected (...); pass --gates "CMD"` — lượt chạy không thể đạt mà không có gate. Node chỉ đếm dòng `it(` / `test(`, không bao giờ đếm `it.only(` / `test.only(`, và prompt gửi thợ liệt kê đúng gate đã nhận diện thay vì mặc định Rust. Thiếu script Node `lint`/`test` bắt buộc cũng fail-closed và nêu tên script; không gate nào dùng `--if-present`.

Từ 0.11.2, runner gọi `gate_summary` một lần trước khi bắt đầu mọi lượt `tasks` hoặc `retake`; nếu lỗi thì in thông báo và thoát 1, không tạo run record. Sau đó `agm-run.sh` commit và chạy `agm gate run` trên commit đó (guard lint-bypass cộng gate). Gate lỗi mà không có thay đổi thêm vẫn `reset --soft` về trạng thái trước commit; nếu gate đã commit hoặc làm bẩn cây, runner chạy `git reset -q --hard <runner-commit>` rồi `git reset -q --soft <head_before>` để model sau thấy đúng diff của worker. Không bao giờ xóa tệp chưa track, và tệp bị gitignore không chặn restore cũng không bị xóa. Từ 0.11.3, restore đọc mọi danh sách git ở dạng NUL-separated (`-z`), nên tên có khoảng trắng và ký tự ngoài ASCII như `thư mục/é x.txt` không lọt qua kiểm tra, và từ chối tệp tracked bị xóa/đổi kiểu nằm dưới một symlink: `tracked path under a symlink at <parent>: <path>`. Truyền `--entry REPO/SLUG` (hoặc đặt `AGM_RUN_ENTRY`) để lưu biên nhận lane mà `agm branch set <ENTRY> status=ready` có thể yêu cầu. `scripts/check_guardrails.py` và một reviewer độc lập vẫn cần trước khi merge.

</details>

```powershell
cargo test                                    # ~190 test
cargo clippy --all-targets
python -I tools/argon_review.py               # nhờ Gemini Argon (qua agy) review theo nhóm mô-đun
python -I tools/sanitize_fixture.py <log.jsonl> <fixture.jsonl>   # làm sạch log thật thành fixture
```

| Thư mục / tệp | Nội dung |
|---|---|
| `src/parse/`, `src/ingest.rs`, `src/opencode.rs`, `src/agy.rs` | Đọc log Codex/Claude/agy (jsonl) và OpenCode (SQLite) |
| `src/store/` | CSDL SQLite (WAL, schema v15, tự migrate) dùng chung giữa daemon và CLI |
| `src/daemon.rs`, `src/hc.rs`, `src/correlate.rs` | Sự kiện herdr-core, client `hc`, ghép terminal ↔ phiên |
| `src/actions.rs`, `src/policy.rs`, `src/rotation.rs`, `src/launch.rs`, `src/git.rs` | Gửi/trả lời/sinh/dừng có bảo vệ, ngân sách, xoay vòng & bàn giao, `launch_spec`, kiểm git |
| `src/hook.rs`, `src/ask.rs` | Hook statusline Claude, agy một lần |
| `src/report.rs`, `src/dashboard.rs`, `src/main.rs`, `src/ops.rs`, `src/tui.rs` | Báo cáo & thống kê, TUI, CLI |
| `docs/superpowers/specs/` · `docs/superpowers/plans/` · `docs/reviews/` | Thiết kế, kế hoạch, báo cáo review |
| `.agents/decisions/p0-research.md` | Kết quả xác minh định dạng log, sự kiện hc, statusline |
| [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md) · [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md) | Hướng dẫn cho agent, ghi chú herdr-core |
| [CHANGELOG.md](CHANGELOG.md) | Lịch sử phiên bản |
