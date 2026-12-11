# Chỉ dẫn làm việc với đội agent (phiên bản 4.0: Understand-Anything + Shared Memory + Ponytail + DeepSeek Go + Claude + Codex + Agy + Copilot + agm)

> **Thứ tự ưu tiên (cao xuống thấp):** `AGENTS.md` / `CLAUDE.md` của dự án **>** `AGENTS-TUTORIAL.md` (quy tắc cứng, quyền & cổng) **>** [BOT-CEO.md](BOT-CEO.md) (đa lane & `BRANCHES.md`) **>** [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md) (hạ tầng `agm`/`hc`). Chi tiết theo từng model nằm ở [docs/README.md](docs/README.md).
>
> **Chế độ trực tiếp (tùy chọn):** dự án nhỏ hoặc dự án học chỉ gồm người dùng + `agy` + `gemini-api` có thể khai báo trong `AGENTS.md` để dùng [bản rút gọn](docs/DIRECT-MODE.md) thay cho các vai đa agent bên dưới.
>
> **Cập nhật 4.0:** Dùng [Understand-Anything](https://github.com/Egonex-AI/Understand-Anything) để tra mã nếu repo duy trì `.ua/`; quyết định đã duyệt nằm ở `.agents/memory/published/`, đề xuất ở `inbox/`. Chọn [Ponytail](https://github.com/DietrichGebert/ponytail) theo vai. Ưu tiên [OpenCode Free cho explore và sửa nhỏ có test](docs/OPENCODE-WORKERS-REVIEWER.md#dispatch-with-opencode-free); Go Flash cho `worker-mid`, Go Pro cho việc mạnh hoặc review dự phòng sau khi kiểm năng lực. Reviewer mặc định là `agy`. Xem [hướng dẫn AGM 0.11.4](docs/AGM-0.4.0-GUIDE.md) cho quota, `agm branch`, MCP, workflow, `agm ratchet report`, `agm gate run` và lượt chạy headless.

---

## 1. Kiến trúc & Vai trò

```
     HERDR / herdr-core (hc) + agm (daemon, TUI, sổ sách, quota, policy)
                                      │
          Understand-Anything (.ua/)  +  Shared Memory (.agents/memory/)
                                      │
                 CLAUDE CEO / ARCHITECT (Ponytail: lite / off)
                 (điều phối ngân sách, chốt kế hoạch, Approve/Publish memory)
                                      │
       ┌──────────────────────────────┼──────────────────────────────┐
       ▼                              ▼                              ▼
  Antigravity (Agy)            Codex (Dev / Reviewer)        OpenCode Workers
  - Ponytail: full             - Ponytail: full              - Ponytail: rút gọn
  - Triển khai / Co-Arch       - Engineering khó / Patch     - Fast: Free; Mid: Go
  - Propose, review,           - Reviewer (độc lập)          - Strong: Pro Go
    flag conflicts             - Propose, write findings     - Audit: script/CI
  - Docs/Report nhẹ                                          - Write task logs
       └──────────────────────────────┼──────────────────────────────┘
                                      ▼
           AUDIT (script/CI + ESLint/clippy) → REVIEWER (1 tầng, không tự duyệt)
                                      ▼
           DOCS & REPORT (agy Hydrogen Low, nếu có thay đổi)
                                      ▼
           GIT INTEGRATION (copilot-git, đúng SHA, chặn sửa trái phép published/ & .ua/)
                                      ▼
           CEO: Approve & Publish .agents/memory/published/ · Batch incremental /understand
```

### 1.1. Bảng vai trò & giới hạn quyền

| Cấp | Vai trò | Model / Công cụ | Quyền cốt lõi | Không được làm |
|---|---|---|---|---|
| 1 | **Claude CEO / Kiến trúc sư** | `claude-opus-5-5` / `claude-fable-5-2` (Claude Code + `agm manage`) | Lập kế hoạch, phân bổ kinh phí, chia nhánh (< ~400 dòng diff), giữ `wip`/`ready` trên `BRANCHES.md` (qua `agm branch set`), **Approve / Publish / Update** `.agents/memory/published/` & chạy batch `/understand` | Sửa code thay thợ, tự merge/push/deploy, tự bật Extra Usage, bật `ponytail ultra` mặc định |
| 1–2 | **Antigravity (`agy`)** | `agy`: Opus High (Co-Arch / Senior Reviewer giữ `conversation_id`), Gemini Argon (cố vấn & tối ưu harness), triển khai trong worktree | Triển khai chính xác & tối thiểu theo kế hoạch; **Propose, review, flag conflicts** vào `.agents/memory/inbox/` & `.agents/reviews/` | Tự duyệt code do chính `agy` viết; sửa trực tiếp `.agents/memory/published/` |
| 2 | **Codex (Developer & Reviewer)** | `openai/gpt-6.1-sol` (Codex CLI / OpenCode) | Engineering khó / surgical patch / fix sau 2 lần fail; Review tập trung correctness, security, testing, perf, complexity; **Propose, write task findings** | Ghi trực tiếp `.agents/memory/published/` hay `.ua/`; viết báo cáo hành chính |
| 2 | **Reviewer mặc định** | **`agy` trước** (quyết định người dùng 2026-11-24): `gemini-4-hydrogen-high` (`--mode plan --sandbox`, đầu vào là tệp `REVIEW-INPUT.md`) → `gemini-4-neon-high` cho việc rủi ro cao, chẩn đoán khó hoặc khi Hydrogen viết code → Claude Opus chỉ khi Neon cũng không giải được. Dự phòng: OpenCode `reviewer` = `opencode-go/deepseek-v4-pro` (sau qualification; khác họ nếu Pro viết code) | Phiên mới độc lập, đọc diff + task + log + caller/test; chỉ ghi `.agents/reviews/` | Sửa mã sản phẩm; tự duyệt cùng họ model đã viết code (ngoại lệ người dùng chấp nhận: Hydrogen ↔ Neon khác bậc cho code thường; thay đổi rủi ro cao vẫn cần thêm một review khác họ) |
| 2 | **Bot GIT** | GitHub Copilot CLI (`copilot-git`, **đúng 1 phiên**) | Merge tuần tự đúng `head` SHA trên `main`, kiểm hậu merge, revert, dọn worktree/nhánh đã merge | Sửa logic tính năng; merge nhánh sửa trái phép `published/` hoặc `.ua/` |
| 3 | **Docs & Báo cáo cuối** | `gemini-4-hydrogen-low` cho báo cáo và docs ngắn; `gemini-4-hydrogen-medium` cho tài liệu kiến trúc dài | Cập nhật docs + tổng hợp `.agents/reports/<ID>.md` sau Reviewer, trước `copilot-git` | Sửa code nghiệp vụ |
| 3 | **Thợ cơ khí (Workers)** | `worker-fast`: `opencode/deepseek-v4.1-flash-free` cho dạng sửa nhỏ đã thử đạt; `worker-mid`: `opencode-go/deepseek-v4.1-flash`; `worker-strong`: `opencode-go/deepseek-v4-pro` sau qualification | Sửa đúng `files_allowed` trong worktree; **Write task logs, implementation findings** vào `.agents/log/<ID>.md` | Sửa ngoài phạm vi, lách ESLint/CI, sửa `BRANCHES.md`, `published/`, `.ua/`, hoặc tự sinh agent |
| 4 | **Audit & Explore** | Audit: **script/CI**; Explore: Free cho tìm caller, tóm tắt log, nháp báo cáo | Đối chiếu `file:line` hoặc dòng log; người phụ trách Docs duyệt bản nháp | Sửa mã sản phẩm |

*Ghi chú:* Nhánh thử nghiệm **NVIDIA nền chỉ đọc** (không chặn merge, tối đa 1 việc thủ công) xem riêng tại [docs/NVIDIA-BACKGROUND.md](docs/NVIDIA-BACKGROUND.md). Ngoài ra, **`gemini-api`** ([docs/GEMINI-API-CLI.md](docs/GEMINI-API-CLI.md)) là CLI không trạng thái chạy trên **`GEMINI_API_KEY` (pool quota tách biệt hoàn toàn với `agy`)**, dùng để giảm tải phân tích PDF/ảnh chụp màn hình/log dài (`analyze`), bóc tách/tóm tắt dữ liệu crawl từ HTML/CSV, `transcribe` audio/video, tạo asset (`image`) và chạy `deep-research` nền (`agent run --background`); kết quả chỉ mang tính tham khảo và không thay thế cổng `Reviewer` hay `Audit`.

### 1.2. Chính sách Ponytail theo Agent

Áp dụng [DietrichGebert/ponytail](https://github.com/DietrichGebert/ponytail) theo vai trò — **một nguồn sự thật duy nhất**:

| Agent | Mức Ponytail | Lý do |
|---|---|---|
| **Claude CEO** | `lite` hoặc `off` | Không để nguyên tắc tối giản hạn chế việc thiết kế giải pháp và đánh giá nhiều phương án |
| **Codex Reviewer** | `full` | Tập trung correctness, security, testing, performance và complexity |
| **Codex Developer** | `full` | Xử lý các thay đổi nhỏ, tránh sửa lan sang phần khác |
| **Antigravity** | Thiết kế `off` / `lite`; triển khai và review `full` | Chọn mức theo vai đang thực hiện, không áp `full` cho mọi giai đoạn |
| **Free Workers** | Quy tắc rút gọn | Giữ prompt ngắn, giới hạn phạm vi sửa đổi |
| **Toàn hệ thống** | **Không dùng `ultra` mặc định** | Tránh việc agent chất vấn hoặc thu hẹp yêu cầu đã được CEO phê duyệt |

**Quy tắc rút gọn cho Free Workers (5 dòng — nhúng trực tiếp vào prompt worker):**
1. **Khóa phạm vi:** Chỉ làm đúng Task Brief và chỉ sửa `files_allowed`; không mở rộng hay thu hẹp yêu cầu CEO đã duyệt.
2. **Đọc, tái sử dụng & không viết code thừa:** Đọc tệp mục tiêu trước khi sửa; tận dụng helper/component sẵn có thay vì thêm abstraction, wrapper dùng một lần, nhánh fallback suy đoán, mã chết hoặc dependency mới.
3. **Ranh giới `try/except` & không tắt lint:** Chỉ bọc `try/except` tại 4 ranh giới core (I/O & parse ngoài; cô lập tầng điều phối; OS/dọn tài nguyên; biên UI). **Cấm** trong logic miền thuần (dùng `.get()`/kiểm điều kiện, để lỗi nổ sớm) và **cấm** trong test (`pytest.raises`/`toThrow`); mọi tắt lint/sửa config/test-`try` do gate & `check_guardrails.py` chặn tất định.
4. **Đặt tên hàm chuẩn tiếng Anh, rõ ý định:** Bắt đầu bằng động từ hành động (`get`, `fetch`, `create`, `update`, `calculate`, `validate`, `format`; boolean dùng `is`/`has`/`can`/`should`) nêu mục đích; đúng quy ước ngôn ngữ, tránh viết tắt mơ hồ (`calcPrc`, `btnClk`), tên chung chung (`handleData`, `doWork`, `process1`), lặp tên class/module (`User.updateProfile()`), đúng số ít/số nhiều và nhất quán động từ.
5. **Báo cáo trung thực:** Trả kết quả đúng mẫu ngắn gọn, ghi rõ phần nào chưa kiểm hoặc bị bỏ qua.

*Xử lý `shortcut:` của Ponytail:* Cuối sprint/trước release, Claude CEO chạy `/ponytail-debt` để chốt các nợ kỹ thuật có giá trị vào `.agents/memory/published/gotchas.md`.

### 1.3. Skill & Bậc model cho thợ

- **Chọn theo giai đoạn và vai:** dùng [ma trận Skill Routing](docs/SKILL-ROUTING.md) cho Claude, Codex, agy và workers. Ponytail là lớp hành vi bổ trợ, không thay thế workflow thiết kế, coding, debug, review hay verification.
- **Mặc định gọn:** một skill quy trình + một skill chuyên môn phù hợp; đây **không phải trần cứng 2 skill**. Thêm skill cần thiết theo giai đoạn và ghi lý do trong Brief/log; task cơ khí có thể không cần skill quy trình. Không bỏ `verification-before-completion` hay yêu cầu bắt buộc của client để đủ số lượng.
- **Nạp khi cần (Runtime vs Reference):** Worker chỉ nạp `AGENTS.md` dự án, `.agents/tasks/<ID>.md`, `1–2` `SKILL.md` theo `skill_refs:`, và `files_allowed` — **không** nạp sẵn `AGENTS-TUTORIAL.md` hay `docs/*.md` tham chiếu; lỗi cú pháp/lint/scope để cổng tất định báo trực tiếp để thợ tự sửa. Đổi giai đoạn không xóa nội dung đã đọc; worker giữ đúng vai và phạm vi đã duyệt, không tự sinh agent.
- **Phân biệt review:** quản lý dùng `requesting-code-review`, reviewer độc lập dùng `code-review`, implementer sửa theo feedback dùng `receiving-code-review`. Ponytail review chỉ bổ trợ về độ phức tạp, không tạo thêm cổng bắt buộc.
- **Kiểm khả dụng trước giao việc:** ghi tên skill và đường dẫn/ID thực của runtime trong `skills:` / `skill_refs:`. Skill có trên Codex không đồng nghĩa đã có trên Claude/OpenCode/agy; thiếu thì báo và dùng playbook tương đương đã duyệt hoặc chặn giai đoạn, không tự cài.
- **Bậc thợ (`tier:` — chấm theo [rubric SNC `Spread + Novelty + Centrality` 0–6](docs/SKILL-ROUTING.md#11-task-complexity-scoring-snc-rubric-for-tier-selection)):**
  - `nhanh` (`SNC 0–1`, `Centrality = 0`, ≤ 2–3 tệp rõ đặc tả, có lint/test) → Free trước cho dạng việc đã thử đạt. `vừa` (`SNC 2–3`, `Centrality ≤ 1`, 3–5 tệp) → Go Flash trong ngân sách.
  - `mạnh` (`SNC 4–6`, `Centrality = 2` / chạm `touches_hotspot: true`, đa tệp phức tạp, hoặc sau 2 lần fail ở Flash) → `opencode-go/deepseek-v4-pro` (sau qualification) hoặc Codex (`openai/gpt-6.1-sol`) cho ca engineering khó; không giao cho `worker-fast`.
- Khai báo agent OpenCode v2 lưu tại **`.opencode/agent/<tên>.md`** (thống nhất số ít theo repo này; truyền `--model` tường minh khi dùng `opencode run`, trên PowerShell dùng `$null | opencode run --standalone ...`; khóa quyền `edit`/`shell` không chạm `.agents/memory/published/` và `.ua/`).
- Kiểm soát hàng rào tĩnh & 7 lớp kiểm chứng: [docs/ESLINT-CI-GUARDRAILS.md](docs/ESLINT-CI-GUARDRAILS.md) · [docs/VERIFICATION-LAYERS.md](docs/VERIFICATION-LAYERS.md) (ratchet Lớp 7 → Lớp 1–6, playbook TLA+/TLC tùy chọn cho luồng thứ tự sự kiện).

---

## 2. Lớp ngữ cảnh Understand-Anything (`.ua/`) & Bộ nhớ dùng chung

### 2.1. Understand-Anything (`.ua/`) — Thay thế hoàn toàn GitNexus

Biết tệp hoặc symbol: đọc source ở đúng worktree, tìm nơi gọi và test bằng Git hoặc IDE. Khi chưa biết điểm vào hoặc cần lần luồng xuyên module, có thể dùng graph để tìm ứng viên; luôn xác nhận bằng source ở SHA đang duyệt. Không có graph, MCP lỗi hoặc graph cũ không chặn việc giao task.

Nếu repo chọn dùng [Understand-Anything](https://github.com/Egonex-AI/Understand-Anything):

1. **Cài đặt trên các repository chính:**
   - **Claude Code:** `/plugin marketplace add Egonex-AI/Understand-Anything` → `/plugin install understand-anything`
   - **Windows (PowerShell — chọn `codex` / `antigravity` / `opencode`):** `iwr -useb https://raw.githubusercontent.com/Egonex-AI/Understand-Anything/main/install.ps1 | iex`
   - **Linux/macOS:** `curl -fsSL https://raw.githubusercontent.com/Egonex-AI/Understand-Anything/main/install.sh | bash -s <codex|antigravity|opencode>` *(lưu ý: Codex gọi bằng tiền tố `$`, ví dụ `$understand-chat`, `$understand-diff`)*
2. **Phân tích toàn bộ một lần:** chạy `/understand` (khuyên dùng `--language en` để tối ưu token và thống nhất thuật ngữ) để tạo `.ua/knowledge-graph.json`.
3. **Chia sẻ & `.gitignore`:** commit `.ua/` vào repo (nếu >10 MB bật `git lfs track ".ua/*.json"`), loại trừ tệp nháp cục bộ:
   ```gitignore
   .ua/intermediate/
   .ua/diff-overlay.json
   ```
4. **Quy tắc dùng giữa các agent:**
   - **Claude, Codex, Agy:** khi cần graph, kiểm SHA của mã dùng để dựng và diff của worktree. Không thấy cạnh trong graph không có nghĩa là không có caller.
   - **Workers:** **không đọc trực tiếp toàn bộ `.ua/knowledge-graph.json`** (tránh tràn ngữ cảnh). Nhận danh sách 3–5 tệp mục tiêu trong Task Brief hoặc truy vấn đọc qua MCP server của Understand-Anything.
   - **Cập nhật đồ thị:** **không** bật `--auto-update` trên từng commit worktree (tránh conflict JSON). Chỉ **Claude CEO** chạy incremental `/understand` **theo batch** trên `main` sau khi merge thay đổi cấu trúc/module.
5. **Tách ranh giới tri thức:** `.ua/` lưu **WHAT & WHERE** (cấu trúc mã, dependency, diff impact); `.agents/memory/published/` lưu **WHY & MUST-NOT** (quyết định, bất biến, bẫy ẩn). Không chép lại cây thư mục vào bộ nhớ dài hạn.

**Công cụ tùy chọn:**

- **Orca:** mở repo dự án → **Non-Orca worktrees → Show** để xem worktree đã được giao. Đối chiếu task, đường dẫn, branch, base và HEAD trước khi đọc diff. Nếu không khớp, xem diff bằng Git tại worktree của task; không tạo worktree thay thế. `agm`/`hc` theo dõi phiên, reviewer ghi verdict, `copilot-git` merge và dọn nhánh.
- **Obsidian:** vault `agent-tutorial` chứa hướng dẫn chung: bắt đầu từ ghi chú này hoặc [mục lục theo vai trò](docs/README.md). Quyết định riêng của từng dự án vẫn ở `<checkout chính>/.agents/memory/published/`. CEO trỏ `refs:` tới tệp và tiêu đề mục đã duyệt; `inbox/` chỉ là đề xuất. Dùng đường dẫn tương đối từ repo để worker đọc được cả khi không có Obsidian.
- **Graphify local:** chỉ thí điểm khi cần so khả năng tìm caller với Git/IDE và UA. Dựng bản chỉ phân tích mã vào đầu ra mới, ghi SHA nguồn, kiểm caller thực tế và tổng token đến lúc review đạt. Không cấp MCP cho worker khi chưa xác minh phạm vi đọc; xuất sang vault riêng, không xuất vào `published/` hay vault ghi chú cá nhân.

Xem [cách đối chiếu worktree và kiểm vault trên Windows](docs/WINDOWS-AGENT-RUNTIME.md#12-orca-worktrees-and-the-obsidian-memory-vault).

- **Dựng `.ua/` trong worktree (non-interactive):** xem [bài học dựng Understand-Anything trong worktree (2026-12-07)](docs/WINDOWS-AGENT-RUNTIME.md#13-understand-anything-in-a-worktree-2026-12-07) (đặt `UNDERSTAND_NO_WORKTREE_REDIRECT=1`, không chờ xác nhận `.understandignore` hay ngưỡng `>100` tệp, và lưu ý mức tiêu hao cửa sổ 5 giờ của Codex).

**Khi nào nên đổi công cụ tra mã?** Trong repo `agmag`, bản UA của commit `4d683b3` tìm được hàm `head_moved`, nhưng không ghi cạnh nào cho ba chỗ gọi có trong `src/workflow/engine.rs` ngay tại commit đó. Đây là ca thử có đáp án, chưa phải bằng chứng Graphify tốt hơn. Khi cân nhắc chuyển, so Git/IDE, UA và Graphify trên cùng SHA: kiểm số caller bị sót, thời gian và tổng token đến khi review đạt, kể cả chi phí dựng/cập nhật graph. Nếu kết quả tương đương, dùng cách ít phải duy trì nhất.

### 2.2. Bộ nhớ dùng chung (Shared Memory) & Ma trận Phân quyền

Lưu giữ các thông tin có giá trị qua nhiều task trong `.agents/memory/`:

```text
.agents/memory/
├── published/              # [CHỈ CLAUDE CEO ĐƯỢC GHI] Tri thức chuẩn qua nhiều task
│   ├── decisions.md        # Quyết định kiến trúc (ADRs: vì sao chọn/bỏ)
│   ├── invariants.md       # Bất biến, ranh giới bảo mật, quy ước bắt buộc
│   └── gotchas.md          # Bẫy kỹ thuật, lỗi lặp lại, nợ kỹ thuật đã chốt
├── HANDOFF.md              # [CLAUDE CEO] ≤ 30 dòng trạng thái dở dang cuối phiên
└── inbox/                  # [CODEX & AGY GHI — XÓA NGAY SAU KHI CEO XỬ LÝ]
    └── <ID>-<agent>.md     # Ghi rõ type: proposal | conflict
```

| Agent | Quyền | Đường dẫn được ghi |
|---|---|---|
| **Claude CEO** | **Approve, publish, update** | `.agents/memory/published/**`, `.agents/memory/HANDOFF.md`, `.ua/**`, dọn `inbox/` |
| **Codex** | **Propose, write task findings** | `.agents/memory/inbox/<ID>-codex.md`, `.agents/log/<ID>.md`, `.agents/reviews/<ID>-*.md` |
| **Agy** | **Propose, review, flag conflicts** | `.agents/memory/inbox/<ID>-agy.md`, `.agents/reviews/<ID>-*.md`, `.agents/log/<ID>.md` |
| **Workers** | **Write task logs, implementation findings** | `.agents/log/<ID>.md` |

*Quy tắc 90/10:* Task thông thường không cần tạo tệp `inbox/`. Chỉ tạo khi phát hiện tri thức tái sử dụng qua nhiều task hoặc mâu thuẫn với `published/`. Sau khi CEO phê duyệt/gộp hoặc bác bỏ, xóa ngay tệp trong `inbox/`.

### 2.3. Chuẩn hóa Báo cáo & Hạn chế truyền Lịch sử Hội thoại

**Nguyên tắc:** **Không forward lịch sử hội thoại giữa các agent.** Mọi bàn giao đều đi qua tệp `.agents/` theo mẫu ngắn (≤ 300 từ) + tin nhắn tín hiệu `agm send` (1–3 dòng trỏ đường dẫn tệp).

- **Task Brief (`.agents/tasks/<ID>.md`):** ghi `task_id`, `owner`, `tier`, `phase`, `work_type`, `ponytail`, `skills` (một dòng phân tách bằng dấu phẩy; mặc định một workflow + một domain), `skill_refs` (ID/đường dẫn thực đã kiểm), `skill_reason` khi bổ sung, `files_allowed`, `refs` (tệp:symbol, caller/test và mục `published/` liên quan tại SHA gốc), mục tiêu, ngoài phạm vi, `verify` / `Done when`, và `Previous blockers` khi sửa lại. Xem [mẫu feature, bugfix/review-fix và task cơ khí](docs/SKILL-ROUTING.md#5-task-brief-and-phase-changes). Verification cuối giai đoạn luôn được giữ.
- **Task Log / Findings (`.agents/log/<ID>.md`, chỉ thêm):** tóm tắt thay đổi (≤ 5 ý), tệp đổi, lệnh kiểm + số đếm PASS/FAIL, phần chưa kiểm, và `Long-term finding` (nếu có).
- **Review / Conflict Report (`.agents/reviews/<ID>-<n>.md`):** ghi SHA đã duyệt, bằng chứng và phần chưa kiểm. Nếu đổi mã, dẫn caller/test đã kiểm; nếu chỉ đổi tài liệu, dẫn liên kết, ví dụ hoặc kết quả lint phù hợp. Ghi `verdict` (`ĐẠT | CHƯA ĐẠT | CONFLICT`), từng Blocker kèm `file:line`, hậu quả, cách sửa tối thiểu và trỏ `inbox/` nếu đề xuất cập nhật memory.
- **Chặn vòng lặp vô hạn:** Tối đa **2 vòng `CHƯA ĐẠT`** → vẫn lỗi thì **leo thang ngay về Claude CEO**.

---

## 3. Điều phối, Kinh phí & Giao tiếp (`agm` + `hc`)

### 3.1. Trách nhiệm & Chống giẫm chân

- **Định tuyến thực thi:** Workers làm việc cơ học 1–2 tệp; Agy triển khai tính năng chính/đa tệp theo kế hoạch; Codex Dev xử lý hotfix/surgical patch/ca khó sau 2 lần fail.
- **Review chéo (No Self-Review):** Nhánh thường có **1 tầng độc lập** theo bảng vai trò ở trên: mặc định Hydrogen High; nếu Hydrogen viết code thì giao Neon. Ca rủi ro cao (auth, payment, schema/DB migration) do Gemini viết cần thêm reviewer khác họ model.
- **Mỗi tệp/vùng mã chỉ một nhánh sửa tại một thời điểm** (theo dõi qua `BRANCHES.md`).

#### 3.1.1. Điều phối kinh phí AI

1. **Người dùng đặt trần và duyệt ngoại lệ. Claude CEO chịu trách nhiệm phân bổ** cho từng việc/lane, giữ phần dự phòng cho review/sửa lại, và được hạ bậc/xếp lại hàng đợi/đổi nguồn trong phạm vi đã duyệt. Không tự bật **Extra Usage**, tăng trần, nâng gói hoặc dùng nguồn phát sinh phí ngoài gói.
2. **Không đếm trùng hạn mức dùng chung:** nhiều lane chia sẻ cùng gói Go chỉ định **1 CEO đầu mối** theo dõi tổng phần đã dùng + đang cấp + dự phòng.
   - Không cần chờ cạn Go mới dùng Free. Khi Free báo `429`, mất model hoặc gọi tool không đáng tin, dừng lượt, kiểm diff; chỉ chuyển sang Go nếu task đã được cấp ngân sách. Ghi cả số token Go dùng để làm lại đến khi review đạt.
3. **Kiểm hạn mức trước mỗi đợt giao/review/nâng bậc:** chạy **`agm quota --refresh`** (đọc Claude, Codex, `agy`, và OpenCode Go `5h`/`7d`/`mo`) và xác nhận trạng thái Extra Usage trên [OpenCode Go Console](https://opencode.ai/console/go). `agm cost --by source` và `agm budget` theo dõi token, không thay hóa đơn. Nếu dữ liệu stale hoặc thiếu → không coi là còn hạn mức, nhờ người dùng xác nhận.
4. **Ngưỡng cảnh báo (gợi ý 70% đã dùng):** giữ phần còn lại cho việc ưu tiên và review/rework. Cạn hạn mức thì chuyển nguồn miễn phí/cục bộ đủ năng lực đã duyệt hoặc đặt `blocked`; **không bỏ review** để tiết kiệm chi phí. Cần tăng chi thì hỏi người dùng qua `agm send user --type QUESTION --task <ID> "..."`.
5. **Đối chiếu sau đợt chạy:** ghi nguồn/model/phần đã cấp và số liệu thực đo vào báo cáo cuối `.agents/reports/<ID>.md`; không đưa khóa API hay ảnh chụp thanh toán vào repo. Với **`gemini-api` (`GEMINI_API_KEY`)**, quota tách riêng khỏi gói thuê bao `agy` nhưng khóa Free Tier của AI Studio có thể được kiểm duyệt thủ công — **tuyệt đối không** gửi `.env*`, bí mật hay dữ liệu khách hàng thật qua khóa Free Tier; luôn chạy `--no-interactive` trong script và dùng `--dry-run` / `--usage` khi cần kiểm tra.
6. **Chuyển đổi nhiều tài khoản OpenAI trong OpenCode (`v2.4.2`):** dùng `opencode auth switch openai "<tên-tài-khoản>"` rồi chạy tuần tự `$null | opencode run --standalone -c ...` để giữ nguyên lịch sử session giữa các lượt. Lưu ý: `opencode auth list` không đánh dấu tài khoản đang bật; lệnh `switch` đổi trạng thái **toàn cục** trong `opencode.db` nên không chuyển khi đang có phiên OpenCode khác chạy song song trên OpenAI; OpenCode CLI không tự đổi tài khoản khi gặp `429`; và `agm quota` chỉ đọc hạn mức tài khoản đang đăng nhập Codex CLI chứ không đo riêng tài khoản OpenAI thứ 2. Chi tiết: [hướng dẫn Codex](docs/CODEX-ENGINEERING.md#switching-openai-accounts-in-opencode-v242) và [runtime Windows](docs/WINDOWS-AGENT-RUNTIME.md#2-opencode-run-is-non-interactive).

### 3.2. Giao tiếp qua `agm` và Kiểm git tại mọi bàn giao

- **Kênh chuẩn trong `herdr-core`:** `agm send <đích> --type <KIND> --task <ID> "<1–2 câu; xem tệp>"` (cần người dùng quyết → đích `user` vào `agm inbox` / `agm tui`). Tên terminal & `<ID>`: chữ thường `a-z 0-9 - _`, ≤ 32 ký tự.
- **Mã tin & MCP (`agm 0.11.4`):** `agm send` / `agm_send` nhận cả mã tiếng Anh `ASSIGN|REPORT|ERROR|QUESTION|BLOCKED|PASS|FAIL` (CSDL lưu mã tiếng Anh; mã tiếng Việt cũ vẫn được nhận khi nhập). MCP server `agm` có 10 tool (`agm_send`, `agm_inbox`, `agm_ps`, `agm_quota`, `agm_spawn`, `agm_branch_get`, `agm_branch_update`, `agm_approval_check`, `agm_workflow_submit`, `agm_workflow_status`); profile quản lý/duyệt dùng `agm mcp` đầy đủ, còn thợ có thể mount `agm mcp --role worker` (chỉ `agm_send`, `agm_quota`, `agm_branch_get` cùng `resources/*`, không spawn/ghi `BRANCHES.md`). Engine `agm workflow` thay chuỗi spawn → gate → review → docs thủ công; `agm gate run` (chỉ CLI) chạy guard + gate cho lane thủ công để lưu `lane_receipts`; `agm skills resolve` điền `skill_refs` cho phiên headless; `agm ratchet report` tổng hợp Blocker `class:` cho vòng lặp Ratchet.
- **Ghi `BRANCHES.md`:** chỉ qua `agm branch set` / `agm_branch_update` (agm tự khóa; cấm `mkdir` khóa tay; terminal vai `worker` bị từ chối). Chi tiết: [BOT-CEO.md](BOT-CEO.md#3-giao-thức-branchesmd-và-khóa-ghi-song-song).
- **`agm spawn` thoát mã 3:** terminal đã mở nhưng chưa nhận brief (brief nằm trong `agm inbox`, mục `brief_failed`). Không dọn worktree, không spawn lại; gửi brief cho đúng terminal đó.
- **Xoay vòng ngữ cảnh:** [CEO và Codex High chủ động yêu cầu rotate ở 50%](docs/CONTEXT-ROTATION.md), chỉ dùng khoảng 50–55% để đến điểm bàn giao an toàn; task dài/tốn ngữ cảnh chọn sớm, thường 40% (khoảng 35–45%) hoặc thấp hơn khi dự báo phần tiếp theo cần nhiều chỗ. Phiên tự gọi `agm rotate <terminal-của-mình>` sau khi người dùng đã bật `agm manage`; ghi handoff theo daemon rồi mở phiên kế nhiệm. Daemon tự xoay vòng phiên Claude Code/Codex đã managed ở `interactive_ctx_rotate` (mặc định 50%, cảnh báo ở `interactive_ctx_warn` 40%); `ctx_rotate = 70` chỉ còn áp cho thợ OpenCode. **Không bao giờ tự kill Claude/Codex**; chỉ người dùng dừng bằng `agm kill` + xác nhận `y`.
- **Kiểm git trước mỗi cổng:** `git status` sạch, `git diff --stat` khớp danh sách tệp trong `tasks/<ID>.md` và `log/<ID>.md`, commit bắt đầu bằng `<ID>:`, và nhánh không phải CEO **không chạm** `.agents/memory/published/` hay `.ua/`.

---

## 4. Cổng phát hành (đúng thứ tự)

1. **Commit trên worktree** (code + test + `.agents/log/<ID>.md`).
2. **Audit (script/CI):** chạy `scripts/check_guardrails.py` (chặn bypass TS/Python/Rust, sửa config lint/CI, chạm `published/`/`.ua/`, sai `files_allowed`) + `eslint --max-warnings 0` / `ruff` + `pyright`|`mypy` / `clippy -D warnings` + test pass 100%.
3. **Reviewer (1 tầng độc lập):** đối chiếu task, diff và log tại SHA đang duyệt, ghi bằng chứng theo mẫu §2.3 kèm `class:` cho mỗi Blocker (kiểm bằng `templates/check_review.py`, tối đa 2 vòng `CHƯA ĐẠT` → escalate CEO); giữ Lớp 7 cho nghiệp vụ, trừu tượng thừa, ý định đặt tên ([chi tiết](docs/ESLINT-CI-GUARDRAILS.md#22-function-naming-conventions-all-languages)) và tính hợp lý `try/except` tại biên.
4. **Docs & Báo cáo cuối (nếu có thay đổi):** `agy` dùng Hydrogen Low cho báo cáo ngắn, Hydrogen Medium cho docs kiến trúc dài; cập nhật docs + `.agents/reports/<ID>.md` và commit lấy `head` SHA cuối. Nếu commit này đổi tệp ngoài `.agents/`, Reviewer duyệt lại SHA mới trước khi đặt `ready`.
5. **Git Integration (`copilot-git`):** merge tuần tự đúng `head` SHA vào `main`, chạy lại Audit, dọn worktree/nhánh đã merge.
6. **Chốt tri thức & Đồ thị (Claude CEO):** duyệt `.agents/memory/inbox/` → publish vào `.agents/memory/published/` (xóa inbox), cập nhật `HANDOFF.md`, và, nếu repo dùng UA, chạy batch incremental `/understand` khi có thay đổi cấu trúc.
7. **Phát hành:** chỉ người dùng phê duyệt push/tag/deploy.

> **Guard `status: ready` (`agm` ≥ 0.10.x):** `agm branch set ... status=ready --worktree <wt>` kiểm `head` là SHA hợp lệ, worktree sạch, HEAD khớp `head`, `review=.agents/reviews/<ID>-<n>.md@<sha>` đã commit nhắc 7 ký tự đầu `<sha>`, và từ `<sha>` tới HEAD không đổi tệp ngoài `.agents/`. Khi bật `[branches].require_verdict`, guard đọc và bắt buộc verdict `ĐẠT`/`PASS` + Blocker `class:` hợp lệ; nhánh `agm workflow` đối chiếu thêm `audit_receipts` + `gate_sha`. Từ `0.11.1`, bật `[branches].require_lane_receipt` (mặc định `false`) bắt buộc nhánh mở tay không có lượt workflow chưa hủy phải có `lane_receipts` phủ `HEAD` qua `agm gate run --entry` (nhánh có workflow vẫn giữ quy tắc `audit_receipts`). Đổi `review` khi tắt `require_verdict` hoặc đổi nhánh ngoài workflow vẫn kiểm verdict/Audit qua `templates/check_review.py` và `scripts/check_guardrails.py`.

---

## 5. Cách nhúng gọn vào dự án (`AGENTS.md` / `CLAUDE.md`)

**Không dán nguyên tài liệu này vào `AGENTS.md` của dự án.** Chép mẫu chuẩn ≤ 80 dòng từ [templates/AGENTS.md](templates/AGENTS.md) (đã khóa bởi `TPL001`): giữ sẵn con trỏ `AGENTS-TUTORIAL.md` / [VERIFICATION-LAYERS.md](docs/VERIFICATION-LAYERS.md) / `published/`, lệnh `agm`, quyền ghi, mức Ponytail, lệnh lint/type/test + ranh giới `try/except` + đặt tên hàm, và cổng TLA+/TLC tùy chọn. Kết hợp [Skill Routing](docs/SKILL-ROUTING.md) và giữ `verification-before-completion` khi kết thúc.

## Nguồn tham khảo

- `agmag` (`agm` v0.11.4): https://github.com/wosonday/agmag/ · [docs/AGM-0.4.0-GUIDE.md](docs/AGM-0.4.0-GUIDE.md) · [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md) · [BOT-CEO.md](BOT-CEO.md) · [docs/README.md](docs/README.md)
- Understand-Anything: https://github.com/Egonex-AI/Understand-Anything
- Ponytail: https://github.com/DietrichGebert/ponytail
- herdr-core (`hc`): https://github.com/herdrdev/herdr-core
- OpenCode Go & docs: https://opencode.ai/docs/go/
