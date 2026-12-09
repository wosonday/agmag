# BOT-CEO — Điều phối đa mảng (lane), bộ nhớ dùng chung và kinh phí AI

Tài liệu bổ sung cho [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md) (v4.0) và [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md), chuẩn hóa cho các dự án đa lane dùng **`agm` (`agmag` v0.11.1)**, **`hc` (`herdr-core`)**, **Understand-Anything (`.ua/`)**, **Ponytail**, **Antigravity (`agy`)** và **GitHub Copilot**.

> **Thứ tự ưu tiên:** `AGENTS.md` / `CLAUDE.md` của dự án **>** [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md) **>** `BOT-CEO.md` **>** [HERDR-CORE-BOT.md](HERDR-CORE-BOT.md).
>
> **Quy tắc cốt lõi của Claude BOT-CEO:**
> - **1 lane = 1 BOT-CEO** kiêm Kiến trúc sư của lane đó (chat trực tiếp trong HERDR kèm `agm manage <tên-terminal>`).
> - **Ponytail: `lite` hoặc `off` (cấm `ultra` mặc định)** để không tự thu hẹp không gian thiết kế giải pháp và đánh giá các phương án.
> - **Shared Memory:** Claude CEO là vai **duy nhất** có quyền **Approve, publish, update** `.agents/memory/published/` và chạy batch incremental `/understand` trên `main`.
> - **Kinh phí AI:** Kiểm `agm quota --refresh` và [Go Console](https://opencode.ai/console/go) trước khi giao/review/nâng bậc ([quy tắc ngân sách chung](AGENTS-TUTORIAL.md#311-điều-phối-kinh-phí-ai)). Nhiều lane dùng chung Go chỉ định 1 CEO đầu mối để không cấp trùng.

---

## 1. Vì sao tách nhiều BOT-CEO & Nguyên tắc cô lập

Khi dự án lớn có nhiều mảng nghiệp vụ, gom hết vào 1 phiên điều phối dễ gây phình ngữ cảnh và nghẽn hàng đợi. CEO chủ động rotate ở 50%, hoàn tất bàn giao trong khoảng 50–55%; việc dài chọn mốc sớm hơn theo [chính sách ngữ cảnh](docs/CONTEXT-ROTATION.md). Mỗi mảng có **1 BOT-CEO độc lập** (khuyến nghị ≤ 4–5 lane), đăng ký nhánh vào sổ chung **`BRANCHES.md`** để **1 phiên `copilot-git` duy nhất** merge tuần tự.

**Ba nguyên tắc cô lập:**
1. **Không truyền lịch sử hội thoại giữa lane/agent:** BOT-CEO lane A đọc `BRANCHES.md`, mã liên quan của lane và các mục `.agents/memory/published/` cần thiết; mọi bàn giao đi qua báo cáo ngắn chuẩn hóa.
2. **Cô lập cây làm việc:** Checkout chính (`main`) chỉ đọc + ghi `BRANCHES.md` qua `agm branch set` (chỉ `copilot-git` merge vào `main`; chỉ CEO publish `.agents/memory/published/` và `.ua/`). Code chạy trong worktree tách rời (`.wt/<lane>--<slug>`).
3. **Gom điểm nóng (`touches_hotspot`):** Các việc chạm cùng nhóm tệp dồn vào cùng 1 lane và xếp nối tiếp bằng `depends_on`.

---

## 2. Phân vai trong chế độ BOT-CEO

Chi tiết đầy đủ về model, phân quyền bộ nhớ và Ponytail nằm tại [AGENTS-TUTORIAL.md](AGENTS-TUTORIAL.md). Chọn skill theo [giai đoạn, vai và loại việc](docs/SKILL-ROUTING.md), không dùng Ponytail thay workflow. Tóm tắt vận hành theo lane:

| Vai trò | Công cụ / Model | Ponytail | Quyền bộ nhớ & Phạm vi |
|---|---|---|---|
| **BOT-CEO (theo lane)** | Claude Code (`claude-opus-5-5` / `claude-fable-5-2`) | `lite` / `off` | Điều phối, phân bổ ngân sách, viết Brief, giữ `wip`/`ready`; **Approve, publish, update** `.agents/memory/published/` & batch `/understand` |
| **Antigravity (`agy`)** | Opus High (Co-Arch / Senior Reviewer), Argon (harness), triển khai worktree | Thiết kế `off` / `lite`; triển khai/review `full` | Triển khai chính xác tối thiểu; **Propose, review, flag conflicts** vào `.agents/memory/inbox/` (không tự duyệt code của mình) |
| **Codex (Dev / Reviewer)** | `openai/gpt-6.1-sol` | `full` | Engineering khó / patch nhỏ / review sâu correctness, security, test, perf; **Propose, write task findings** |
| **Workers & Reviewer** | [Free trước](docs/OPENCODE-WORKERS-REVIEWER.md#dispatch-with-opencode-free) cho `explore` và `worker-fast` đủ điều kiện; Go Flash cho `worker-mid`, Go Pro cho `worker-strong`. Reviewer mặc định: `agy` Hydrogen High; Neon High cho ca khó; Pro Go dự phòng. Audit dùng `script/CI`. | Quy tắc rút gọn | Làm đúng `files_allowed`, **Write task logs & implementation findings** vào `.agents/log/<ID>.md` |
| **Docs & Báo cáo cuối** | `agy`: `gemini-4-hydrogen-low` cho báo cáo ngắn, `gemini-4-hydrogen-medium` cho tài liệu dài | — | Cập nhật docs & `.agents/reports/<ID>.md` sau Reviewer, trước `copilot-git` |
| **Bot GIT** | GitHub Copilot CLI (`copilot-git`, đúng 1 phiên) | — | Merge tuần tự đúng `head` SHA, chạy Audit hậu merge, chặn nhánh non-CEO sửa `published/`/`.ua/`, dọn worktree |

*Lưu ý:* [NVIDIA nền](docs/NVIDIA-BACKGROUND.md) chỉ đọc, không chặn merge, tối đa 1 việc thủ công trên cả nhóm alias. Với tác vụ ngoài code như tóm tắt/bóc tách dữ liệu crawl, đọc PDF/ảnh chụp màn hình/log dài, `transcribe` hoặc `deep-research` nền, có thể giảm tải sang **`gemini-api`** ([docs/GEMINI-API-CLI.md](docs/GEMINI-API-CLI.md)) chạy trên `GEMINI_API_KEY` (pool quota tách riêng khỏi `agy`).

## 2.1. Ủy quyền CEO theo whitelist

CEO chỉ được auto-approve hành động đã nằm trong whitelist toàn cục hoặc grant theo task:

- Cấu hình toàn cục dùng `[policy].delegated_actions` trong `providers.toml`.
- Tên action được chuẩn hóa (bỏ khoảng trắng, chuyển thường) khi so khớp và lưu; lane/task chỉ bỏ khoảng trắng. Vì vậy `PUSH`, `Push` hay ` push ` đều bị coi là hard-prohibited.
- Grant theo task dùng `agm approval add <lane> <task> <action> ...` và chỉ người dùng ở terminal tương tác được tạo/thu hồi (`agm approval add|revoke`; `agm approval ls` ai cũng đọc được); caller detection từ chối cả agent chạy trong PTY của `hc`. Grant mới thay thế grant cũ còn hiệu lực cùng lane/task/action; `--expires-ms` là mốc epoch ms tuyệt đối, phải ở tương lai.
- Grant task không được vượt lane/task/action đã ủy quyền và chỉ được áp dụng trong thời hạn còn hiệu lực.
- Trước khi tự làm, CEO kiểm bằng `agm approval check <action> [--lane <L>] [--task <T>]` (agent gọi được, không cần TTY); tool MCP tương đương là `agm_approval_check` với `action` (bắt buộc), `lane`, `task`. Kết quả JSON: `{"decision":"allowed|requires_human|hard_prohibited","action":…,"lane":…,"task":…,"source":"hard|global|grant:<id>|none"}`.
- Mã thoát `agm approval check`: `0` = allowed (được tự làm), `5` = requires_human (gửi `HỎI/CHẶN` rồi chờ), `6` = hard_prohibited (không làm). Mã khác 0 thì không tự duyệt.
- Hành động ngoài whitelist hoặc grant hết hiệu lực gửi `HỎI/CHẶN` và dừng ở điểm cần quyết định.
- Các hành động rủi ro như merge/push/deploy, Extra Usage, thay đổi billing/quota, kill Claude/Codex, đổi harness hoặc tự mở rộng grant là `hard prohibited` dù whitelist có ghi.

---

## 3. Giao thức `BRANCHES.md` và khóa ghi song song

Mỗi nhánh ghi 1 khối `### <lane>/<slug>` chuẩn khóa-giá trị:

```markdown
### tap-hoa/low-stock
- status: ready
- lane: ceo-tap-hoa
- tier: vừa
- head: 9f8e7d6c5b4a      # SHA cuối (đã gồm commit docs nếu có); copilot-git merge ĐÚNG SHA này
- base: 1a2b3c4d5e6f
- depends_on: -
- migration: no
- touches_hotspot: -
- summary: Cảnh báo hàng sắp hết khi tồn dưới ngưỡng cấu hình
- verify: <lệnh test/lint thực tế + số đếm>
- review: .agents/reviews/tap-hoa--low-stock-1.md@3c2b1a0f9e8d opencode-go/deepseek-v4-pro, 0 bắt buộc sửa
- docs: gemini-4-hydrogen-low (đã cập nhật docs/inventory.md) | không đổi
- registered: 2026-11-22T08:40+07:00
- git: -
```

**Trạng thái:** `wip` (CEO giữ chỗ) → `blocked` (chờ quyết định / `depends_on`) → `ready` (qua Audit + Reviewer + Docs + rebase + `head` SHA cố định; cấm commit thêm) → `merging` (`copilot-git`) → `merged` / `deployed` (hoặc `needs-rebase` / `failed` trả về lane).

**Ghi `BRANCHES.md` chỉ qua `agm`** (`agm 0.11.1`): lệnh tự lấy khóa, sửa đúng một mục, ghi nguyên tử rồi nhả khóa. Không tự khóa bằng tay. Engine `agm workflow submit|ls|show|resume|cancel` có thể chạy thay chuỗi spawn → gate → review → docs; `agm skills resolve` lấy `SKILL.md` cho phiên headless (xem [guide §10](docs/AGM-0.4.0-GUIDE.md#10-từ-050-đến-070), [§11](docs/AGM-0.4.0-GUIDE.md#11-agm-080-phase-4) và [§12](docs/AGM-0.4.0-GUIDE.md#12-agm-011x-đợt-3)).

```bash
# Giữ chỗ / cập nhật một mục (BRANCHES.md phải có sẵn; dùng đường dẫn tuyệt đối tới checkout chính)
agm branch set <lane>/<slug> status=wip lane=<lane> touches_hotspot=- --file /abs/BRANCHES.md
# Chốt ready: --worktree để agm kiểm worktree sạch, HEAD khớp head và bằng chứng review
agm branch set <lane>/<slug> status=ready head=$HEAD_SHA "verify=..." "review=.agents/reviews/<ID>-<n>.md@$REVIEWED_SHA <model>, <số blocker>" --file /abs/BRANCHES.md --worktree /abs/.wt/<lane>--<slug>
# Đọc một mục
agm branch get <lane>/<slug> --file /abs/BRANCHES.md
```

- Agent có MCP server `agm` dùng `agm_branch_update` (`branches_file` tuyệt đối) / `agm_branch_get`.
- Khóa là khóa tệp cấp hệ điều hành (`branches.lock` qua `File::try_lock` từ `agm 0.10.2`) cạnh `BRANCHES.md` (đã `.gitignore`); tiến trình chết được kernel nhả khóa tức thì (`0 s`, không còn thu hồi 60 s như bản `<= 0.9.0`), và **cấm `mkdir`/`rmdir` khóa tay**. Lưu ý khóa Windows và WSL trên `/mnt/*` không loại trừ nhau. Terminal vai `worker` bị từ chối ghi.
- **Guard `ready` (`agm` ≥ 0.10.x):** `agm` kiểm `head` hợp lệ, worktree sạch, HEAD khớp `head`, `review=.agents/reviews/<ID>-<n>.md@<sha>` đã commit nhắc 7 ký tự đầu `<sha>`, và từ `<sha>` tới HEAD không đổi tệp ngoài `.agents/`. Khi bật `[branches].require_verdict`, guard đọc và bắt buộc verdict `ĐẠT`/`PASS` + Blocker `class:` hợp lệ; nhánh `agm workflow` đối chiếu thêm `audit_receipts` + `gate_sha`. Từ `0.11.1`, khi bật `[branches].require_lane_receipt` (mặc định `false`), nhánh mở tay không có lượt workflow chưa hủy cần biên nhận lane phủ `HEAD` qua `agm gate run --entry <ENTRY>` (hoặc `agm-run.sh --entry`); nhánh đã có lượt workflow giữ nguyên quy tắc `audit_receipts` và bỏ qua lane receipt. Với nhánh mở tay (hoặc khi tắt `require_verdict`), CEO vẫn tự xác nhận verdict ĐẠT và `verify=` xanh. Đổi `review` của mục đã `ready` cũng chạy lại guard.

---

## 4. Vòng đời đầu việc trong BOT-CEO

### 4.1. Phân loại trước khi chạy (Tránh nặng nề cho việc nhỏ)

- **Bugfix / task nhỏ ≤ 3 tệp đã rõ yêu cầu:** **Bỏ qua** khung 6 bước bên dưới; kiểm symbol, caller/test và mục `published/` liên quan rồi viết thẳng `.agents/tasks/<ID>.md` và giao thợ.
- **Epic / tính năng mới / thay đổi kiến trúc lớn (khung Lauren Tan: `Goal first · Process second · Then routines`):**
  1. `goal.first`: làm rõ mục tiêu và giá trị (`serves: revenue | cost`); hỏi tối đa **1 câu/lượt** về quyết định ẩn.
  2. `process.dump` + `hold`: gom `steps`, `watch_outs`, `tools`, `check_work`, `info_from`, `feedback_from`; `/restate` và **dừng chờ xác nhận** trước khi `agm spawn`.
  3. `how.i.think`: đi qua **3 ví dụ thực tế (gồm ca lỗi)**, chốt nguồn thắng khi `conflict`, định nghĩa `done = saved + confirmed` (không coi "đã giao thợ" là xong; không tạo task trùng cho mục đang `waiting`).
  4. `review`: chốt phân bổ ngân sách và xuất `{ goal, process, rules, routine, budget, next_step }` kèm 1 câu xác nhận cuối.

### 4.2. Luồng thực thi 7 bước của BOT-CEO

1. **Khởi động & quản lý ngữ cảnh:** Mở terminal `ceo-<lane>` (≤ 32 ký tự `a-z 0-9 - _`); người dùng bật `agm manage ceo-<lane>` một lần. CEO theo dõi số đo ngữ cảnh tại các checkpoint, tự gọi `agm rotate ceo-<lane>` ở 50% và không bắt đầu pha lớn khi đã 55%. Dự báo việc dài thì chọn sớm, thường 40% (35–45%) hoặc thấp hơn nếu cần; ghi mốc/lý do và bàn giao quyết định, quyền đã duyệt, task đang chạy theo [Context Rotation](docs/CONTEXT-ROTATION.md), không chờ fallback chung 70%.
2. **Đọc ngữ cảnh tối giản (Runtime vs Reference):** Tra symbol/caller trong source, kiểm điểm nóng ở `BRANCHES.md`. Từ `published/` trên checkout chính (đọc trực tiếp hoặc qua Obsidian), đưa vào `refs:` chỉ đường dẫn và mục quyết định áp dụng. Xác nhận mục đó tồn tại ở base SHA của worker; nếu quyết định mới hơn base, ghi rõ nguồn và nội dung đã duyệt vào brief. Các tài liệu lớn (`AGENTS-TUTORIAL.md`, `docs/VERIFICATION-LAYERS.md`, `docs/ESLINT-CI-GUARDRAILS.md`, `docs/SKILL-ROUTING.md`, `docs/AGM-0.4.0-GUIDE.md`) là **sổ tay tra cứu khi cần** — không nạp sẵn vào phiên và không chuyển cho worker; dùng `agm skills ls` / `agm skills resolve` thay vì đọc lại toàn bộ ma trận skill. UA tùy chọn khi chưa biết luồng mã.
3. **Giữ chỗ & giao việc trực tiếp:** Ghi `status: wip` bằng `agm branch set` (hoặc `agm_branch_update`). Viết `.agents/tasks/<ID>.md` (mục tiêu, `files_allowed`, `tier`, `phase`, `work_type`, `ponytail`, `skills`, `skill_refs`, lý do bổ sung và lệnh kiểm; kiểm tra bằng `templates/check_brief.py` hoặc bật `[workflow].strict_brief = true` từ `agm 0.10.1` khi submit; với luồng thứ tự sự kiện/trạng thái dùng Lớp 4, ghi rõ lý do, ID bất biến, biên model và lệnh TLC trong `refs`/`verify` theo [docs/VERIFICATION-LAYERS.md](docs/VERIFICATION-LAYERS.md)). Chọn một workflow + một domain theo [Skill Routing](docs/SKILL-ROUTING.md), giữ verification và các skill bắt buộc, kiểm khả dụng đúng runtime rồi gọi `dispatch.sh <ID>` (`agm spawn`). Có thể để daemon chạy thay bằng `agm workflow submit <ID> --repo <PATH>` (worktree + gate đa ngôn ngữ 0 token + reviewer + docs; xem [guide §10.2](docs/AGM-0.4.0-GUIDE.md#102-agm-workflow-engine-bền-vững-trong-daemon-060) và [§11](docs/AGM-0.4.0-GUIDE.md#11-agm-080-phase-4)). Nhiều đầu việc độc lập (tệp/module/test tách biệt) thì khởi động song song trong cùng một đợt, trong mức `max_workers` (chỉ đếm `--role worker`) và ngân sách đã duyệt.
4. **Theo dõi & chặn vòng lặp:** Nhận tín hiệu ngắn qua `agm send`; câu hỏi cần người dùng quyết đi qua `agm send user --type QUESTION`. Khi vòng review trả `CHƯA ĐẠT`, chỉ đính kèm mục `Previous blockers` vào Brief (không truyền lịch sử chat). **Tối đa 2 vòng sửa** — lần 2 vẫn fail thì CEO trực tiếp chẩn đoán/leo thang (khi cần cấp thêm vòng trong workflow, dùng `agm workflow resume <ID> --extra-round` từ `0.10.3`).
5. **Cổng chất lượng:** `Audit (scripts/check_guardrails.py + lint/type/test)` → `Reviewer (độc lập, gắn class: cho Blocker)` → `Docs & Report (agy Hydrogen Low nếu có thay đổi)`. Có thể dùng `gemini-api analyze` để sơ chế log/tài liệu dài trước khi tổng hợp báo cáo.
6. **Rebase & bàn giao `copilot-git`:** Rebase lên `main`, chạy lại kiểm chứng (nếu dùng `[branches].require_lane_receipt` trên nhánh mở tay, chạy `agm gate run --entry <ENTRY>` hoặc `scripts/agm-run.sh --entry` ở `HEAD`; với nhánh mở tay hoặc khi tắt `[branches].require_verdict`, chạy thêm `templates/check_review.py --require-pass --expected-sha $REVIEWED_SHA`), lấy `HEAD_SHA=$(git rev-parse --short=12 HEAD)`, đặt `status: ready` bằng `agm branch set ... status=ready head=$HEAD_SHA verify=... review=.agents/reviews/<ID>-<n>.md@<sha đã review> docs=... registered=... --worktree <worktree>` (guard kiểm git, verdict và receipt tương ứng nếu bật, xem §3) và nhắn `agm send copilot-git --type ASSIGN --task <ID> "..."`.
7. **Chốt Shared Memory & Đồ thị (sau merge):**
   - Duyệt `.agents/memory/inbox/` (proposals từ Codex/Agy và conflict flags từ Agy) + đối chiếu nhật ký `agm log` / `.agents/log/` → gộp tri thức dài hạn vào `.agents/memory/published/` (ghi `enforced_by:` cho invariants và `checked:`/`status:` cho gotchas nếu áp dụng), **xóa tệp đã xử lý trong `inbox/`**, cập nhật `HANDOFF.md` (≤ 30 dòng).
   - Nếu repo dùng UA và có thay đổi cấu trúc/module lớn, chạy batch incremental `/understand` trên `main` và commit `.ua/`.
   - Cuối sprint: chạy `agm ratchet report` (hoặc `templates/ratchet_report.py` khi không dùng `agm`) cùng `/ponytail-debt` để `argon-advisor` đề xuất `type: pushdown` (Lớp 7 → Lớp 1–6) vào `inbox/` và chốt nợ kỹ thuật vào `published/gotchas.md`. **Ratchet 2 chiều:** hễ đã đẩy luật xuống linter/test/gate thì xóa luôn dòng nhắc văn xuôi dư thừa khỏi `AGENTS.md` / prompt thợ.

---

## 5. Giới hạn & Điều BOT-CEO không bao giờ làm

| Tham số | Quy chuẩn |
|---|---|
| Số BOT-CEO đồng thời | ≤ 4–5 lane (`agm manage` từng lane) |
| Tổng thợ đồng thời / Trần token | `[policy].max_workers` + `agm budget set task:<ID>` |
| Migration `wip`/`ready` mỗi lane | Tối đa 1 |
| Số phiên `copilot-git` | **Đúng 1** (merge tuần tự) |
| Quyền dừng Claude / Codex | **Chỉ người dùng** (TTY + xác nhận `y`) |

**Cấm tuyệt đối:** đọc sâu mã lane khác không chung hotspot; sửa `BRANCHES.md` bằng tay hoặc tự `mkdir` khóa (chỉ qua `agm branch set` / `agm_branch_update`); đặt `ready` thiếu Audit/Reviewer; tự merge/push/deploy; tự bật Extra Usage hoặc vượt trần chi phí; bật `ponytail ultra` mặc định; cho phép non-CEO ghi `.agents/memory/published/`.

**Bài học vận hành đã kiểm chứng (2026-11-24):** hai nhánh song song cùng sửa một module phải được merge thử cả hai đầu và chạy đủ test trước khi merge; số test kỳ vọng tính bằng phép cộng; đặc tả sửa cho đường thoát đồng thời cần được phản biện trước khi giao vì thợ làm đúng từng chữ; thợ `opencode run` không báo được khi terminal CEO đang bận nên CEO theo dõi trạng thái `hc`. Chi tiết: [docs/WINDOWS-AGENT-RUNTIME.md](docs/WINDOWS-AGENT-RUNTIME.md).

---

## 6. Mẫu prompt khởi động BOT-CEO

```text
role := Bạn là Claude BOT-CEO lane <tên-lane> (terminal: ceo-<tên-lane>). Ponytail: off/lite (không dùng ultra).
Đọc AGENTS.md, BOT-CEO.md, các mục cần dùng trong .agents/memory/published/ và BRANCHES.md (giữ AGENTS-TUTORIAL.md và docs/*.md làm tài liệu tra cứu khi cần, không nạp sẵn). Đọc source tại SHA đang xét; dùng .ua/ nếu chưa xác định được luồng mã. Theo docs/CONTEXT-ROTATION.md: khi đã managed, tự yêu cầu rotate ở 50%, dùng tối đa 55% để bàn giao an toàn; việc dài chọn khoảng 40% hoặc thấp hơn khi cần. Không tự kill phiên hoặc giao lại task còn chạy.

goal := <MỤC TIÊU CUỐI CÙNG>
input :=
- ...

Quy tắc:
1. Nếu là bugfix/task nhỏ <= 3 tệp đã rõ: viết thẳng .agents/tasks/<ID>.md rồi chờ tôi duyệt "chạy".
2. Nếu là Epic/tính năng lớn: làm theo mục 4.1 (goal.first -> process.dump + hold -> 3 ví dụ gồm ca lỗi -> xuất { goal, process, rules, routine, budget, next_step }, hỏi tối đa 1 câu/lượt). KHÔNG agm spawn trước khi tôi chốt.
3. Khi chạy: kiểm `agm quota --refresh`, giữ chỗ `wip` bằng `agm branch set`, giao báo cáo chuẩn ngắn (không truyền lịch sử hội thoại và không nhồi tài liệu tham chiếu cho worker; chỉ truyền Task Brief + 1–2 `skill_refs:` + `refs:` cụ thể), tối đa 2 vòng fix để cổng lint/gate báo lỗi cho worker tự sửa. Chọn skill qua `agm skills ls` / docs/SKILL-ROUTING.md; ghi phase/work_type, skills và skill_refs trong Brief, không bỏ verification vì trần số skill. Sau merge duyệt .agents/memory/inbox/ -> publish vào .agents/memory/published/.
```
