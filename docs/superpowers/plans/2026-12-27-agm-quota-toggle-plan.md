# AGM · Tạm ẩn và bật lại quota theo provider

> **For agentic workers:** Dùng superpowers:subagent-driven-development hoặc superpowers:executing-plans khi CEO giao triển khai. Đánh dấu từng bước bằng ô kiểm.

**Bàn giao CEO · 27/12/2026 · Chờ triển khai.** Nền đã đọc là AGM 0.12.0, main `15f1cec`, đi trước origin/main một commit. Đề xuất 0.13.0 vì bổ sung CLI và cấu hình. CEO kiểm tra lại HEAD, nhánh đang làm và số phiên bản trước khi chia việc. Không coi tài liệu này là phê duyệt phát hành.

**Mục tiêu** — Tạm ẩn `opencode-go` và `codex@wsl` ngay ở lần vẽ kế tiếp, ngừng truy vấn hạn mức của chúng, giữ nguyên OpenCode thường, Codex Windows, Agy WSL và lịch sử. Khi người dùng bật lại, chỉ kiểm tra nguồn vừa bật.

**Công nghệ** — Rust, clap, serde, TOML, SQLite qua rusqlite. Một daemon Windows quản lý cả Ubuntu-D. Đọc [kế hoạch 0.12.0](2026-12-12-agm-0.12.0-plan.md), handoff nội bộ 18 và 20 trong `.agents/handoff/` nếu có. Đặc tả và tiêu chí nghiệm thu nằm ngay trong file này.

## Đặc tả đã thống nhất

```powershell
agm quota disable opencode-go
agm quota disable codex@wsl
agm quota enable codex@wsl
agm quota enable opencode-go
```

Hai lệnh đầu dùng khi ngừng thuê bao. Chỉ chạy từng lệnh bật khi cần dùng lại. Cấu hình tương ứng trong phần `[policy]` hiện có của `providers.toml`:

```toml
[policy]
disabled_quota_providers = ["opencode-go", "codex@wsl"]
```

| Thao tác | Điều kiện nghiệm thu |
|---|---|
| Tắt | Không còn hàng của bất kỳ cửa sổ nào trong CLI, JSON, TUI, Board, MCP hay chú thích quota quá hạn. Không mở truy vấn mới từ daemon hoặc `quota --refresh`, kể cả khi chọn `--account wsl`. |
| Trong lúc tắt | Vẫn quét phiên, token, chi phí và log cục bộ. Mẫu quota có sẵn trong log được phép nhập thụ động để giữ lịch sử và chính sách. Không dùng log mới để tự bật lại. |
| Bật | Bỏ bộ lọc, kiểm tra một lần đúng tài khoản. Khi chưa có mẫu hợp lệ, báo rõ chưa có dữ liệu. Khi lỗi, giữ trạng thái đã bật, báo lỗi, giữ tuổi mẫu cũ và không tạo quota giả. |
| Sau khi bật | Tuân thủ lịch cấu hình. Với `opencode_quota_poll_min = 0` đang dùng trên máy, vẫn kiểm tra một lần khi bật rồi thông báo lịch tự động đang tắt. Muốn kiểm tra đều thì đặt lại số phút dương. |
| Không cấu hình | Mặc định danh sách rỗng. Giữ nguyên hành vi 0.12.0, kể cả khả năng refresh thủ công khi chỉ đặt chu kỳ bằng 0. |

## Ràng buộc chung và 5 điểm CEO cần rà

1. **Định danh (A1)** — Dùng tên chuẩn `codex@wsl`, không nhận `codex-wsl`, không so tiền tố. `opencode` là công cụ, `opencode-go` là gói. Không sửa `accounts.*.tools`, đăng nhập, template hay model.
2. **Dữ liệu cũ (A2)** — Bộ lọc độc lập với `quota_retire_days` (máy hiện đặt 8 ngày). Không dùng `forget`, không sửa timestamp, flag limited, cursor, budget hay lịch sử khi tắt.
3. **Tác vụ đang chạy (A3)** — Lệnh tắt không hủy cưỡng bức tiến trình. Cho phép lần đọc đã khởi chạy kết thúc, không để kết quả cũ ghi đè mẫu mới hoặc làm hàng đã ẩn xuất hiện.
4. **Lỗi khi bật (A4)** — Không gọi refresh toàn bộ, không thử lặp vô hạn, không giả lập 100% còn lại. Phân biệt lỗi lưu trạng thái và lỗi truy vấn sau khi lưu.
5. **An toàn ngân sách (A5)** — Chỉ lọc phần trình bày và truy vấn chủ động. Vẫn áp dụng hard block, stale/missing, cảnh báo ngân sách và rotation theo chính sách hiện hành. Người dùng có thể vẫn thấy tên provider trong cảnh báo an toàn.

## Kiến trúc và phân công đề xuất

Dùng một nguồn trạng thái là `providers.toml`. CLI sửa đúng một mảng, daemon và giao diện đọc thay đổi ở chu kỳ kế tiếp. Không thêm DB, migration, dịch vụ theo dõi file hay chu kỳ riêng cho từng distro. Lần đầu ưu tiên hai nguồn có truy vấn độc lập là `codex` (từng account) và `opencode-go` (win). Với Claude chỉ có hook và Agy trả nhiều nhóm trong một lần gọi, không hứa dừng riêng từng nhóm. Báo rõ nguồn chưa hỗ trợ khi nhập thay vì âm thầm bỏ qua. CEO chốt giới hạn này trước A1.

**Thứ tự** — A1 → A2 và A3 song song → A4 → A5 → A6. Một người tích hợp duy nhất sửa `src/main.rs` và `tests/cli_test.rs`. Agy WSL giao thay đổi poller và kiểm thử cho người tích hợp. OpenCode dùng model thường miễn phí. Agy Windows rà độc lập các ràng buộc ngân sách. Không cần Codex WSL hay Go.

**Quy trình từng việc** — Dùng worktree và `AGM_HOME` tạm riêng, không dùng DB cá nhân. Viết test trước, chạy lệnh của việc đó để xác nhận thất bại đúng nguyên nhân, sửa tối thiểu, chạy lại thấy số test thực chạy lớn hơn 0 và không lỗi. Lưu kết quả, diff và commit riêng trên nhánh được CEO giao. Không tự merge hay deploy.

### A1 · OpenCode và người tích hợp — định danh, đọc và ghi cấu hình

- [ ] Trong `tests/config_test.rs`, kiểm tra thiếu khóa, mảng rỗng, trùng tên, sai account, tên có khoảng trắng, `codex` và `codex@wsl` độc lập, tên Go khác công cụ. Thử cả file có chú thích, CRLF, khóa lạ, TOML hỏng, file chưa tồn tại và hai lệnh ghi cạnh tranh.
- [ ] Trong `src/config.rs`, thêm `Policy.disabled_quota_providers: Vec<String>` mặc định rỗng và `Policy::quota_disabled(&self, provider: &str) -> bool`. Dùng `Config::provider_for_account` và `effective_accounts()` để xác thực. Cho phép gỡ một tên đã lưu khi account vừa bị bỏ. Không để khóa cũ làm mất quyền sửa cấu hình.
- [ ] Đặt hàm `set_quota_disabled(path: &Path, provider: &str, disabled: bool) -> Result<bool>` trong `src/config.rs`, trả về có thay đổi hay không. Khóa ghi giữa các CLI, đọc lại trước sửa, từ chối ghi đè nếu nội dung đã đổi. Dùng `toml_edit` để bảo toàn phần ngoài mảng (khai báo trong `Cargo.toml`, cập nhật `Cargo.lock`). Nếu chưa có file, dùng bản nhúng `assets/providers.default.toml` làm nền. Ghi tạm cùng thư mục, xác thực bằng `Config::load`, thay thế nguyên tử, giữ quyền truy cập. Lỗi phải giữ nguyên bản gốc.
- [ ] Dùng lại cùng bộ đọc cho daemon, TUI và Board. So nội dung file mỗi chu kỳ, chỉ phân tích lại khi đổi, chỉ áp dụng nóng danh sách tắt. Test hai bản cùng kích thước và mtime, file đang sửa dở giữ bản tốt gần nhất và cảnh báo một lần. Khởi động với file hỏng vẫn báo lỗi. Chạy `cargo test --locked --test config_test`.

### A2 · OpenCode — ẩn ở nguồn báo cáo

- [ ] Tạo fixture `tests/report_test.rs` với 3 cửa sổ mỗi nguồn, gồm mẫu mới, stale, retired, limited. Thử ẩn một, cả hai, bật lại và `quota_retire_days = 0`. So hàng và cờ gốc theo từng provider trước/sau.
- [ ] Trong `src/report.rs` dùng cùng điều kiện ở `quota_with_config` và `retired_quota`. Giữ nguyên ngữ nghĩa stale, reset và thứ tự các dòng còn lại. Bật lại vẫn áp dụng tuổi mẫu, không ép hiện mẫu đã retired.
- [ ] Nối bộ đọc A1 ở vòng refresh `src/tui.rs`, `src/board/mod.rs`. Kiểm tra đường đi qua `src/dashboard.rs::snapshot`, `src/board/global_view.rs`, `src/mcp.rs`. Khi ẩn hết, UI không lỗi và không hướng dẫn refresh vô ích. Không lọc lịch sử phiên hoặc chi phí.
- [ ] Chứng minh cùng tiến trình đang mở cập nhật sau khi sửa TOML. Chạy `cargo test --locked --test report_test --test dashboard_test --test board_runtime_test --test board_view_test --test mcp_test`.

### A3 · Agy WSL và người tích hợp — chặn truy vấn chủ động

- [ ] Trong `tests/wsl_quota_test.rs`, `tests/codex_quota_test.rs`, `tests/opencode_quota_test.rs` dùng fake fetch đếm lần gọi và đồng hồ giả. Tắt giữa hai tick, đang chờ kết quả, bật sau nhiều tick, bật khi chu kỳ 0, lỗi mạng và trường hợp Windows vẫn chạy.
- [ ] Người tích hợp nối A1 vào `src/main.rs` tại vòng poller khoảng dòng 2120–2160 và nhánh refresh khoảng 1545–1607. Dùng chung tên provider chuẩn trước khi gọi fetch. Không đổi `scan_accounts` hay parser. Kiểm tra cả refresh có và không có bộ lọc account.
- [ ] Trong `src/codex_quota.rs`, `src/opencode_quota.rs` tách việc thu kết quả đang chờ khỏi quyền khởi chạy lần tiếp. Khi tắt, bỏ kết quả chờ của nguồn đó. Kiểm thử tắt và bật nhanh giữa hai tick để mẫu cũ không ghi đè dữ liệu hay cờ limited mới hơn. Không nhân luồng và không đổi nhịp tài khoản khác.
- [ ] Chạy `cargo test --locked --test wsl_quota_test --test codex_quota_test --test opencode_quota_test --test daemon_test`. Trên Ubuntu-D dùng target riêng trên hệ tệp Linux.

### A4 · Người tích hợp — CLI và kiểm tra một lần khi bật

- [ ] Trong `tests/cli_test.rs` dựng `AGM_WSL_BIN`, `AGM_OPENCODE_BIN`, `AGM_CODEX_BIN`, `AGM_AGY_BIN` giả. Ghi argv và đếm đúng truy vấn quota, phân biệt lệnh WSL phục vụ scan. Không gọi tài khoản thật. Chạy `cargo test --locked --test cli_test`.
- [ ] Mở rộng `QuotaCmd` trong `src/main.rs`. Áp dụng `require_operator` như `forget`, từ chối kết hợp mơ hồ với `--refresh` hoặc `--account`. Kiểm thử thiếu quyền, đối số sai, lặp cùng lệnh không ghi lại file và không gọi mạng, `--json` không lẫn văn bản. Giữ schema danh sách quota hiện tại.
- [ ] Sau khi lưu thành công, chỉ chuyển từ tắt sang bật mới gọi một lần đường fetch/record đích của A3. Trả JSON gồm `provider`, `disabled`, `changed`, `refresh` (skipped, ok hoặc failed). Lỗi truy vấn trả mã khác 0 và chỉ rõ trạng thái bật đã lưu. Không gọi `forget`. Chỉnh TOML thủ công chỉ thay bộ lọc và lịch ở tick sau, không kích hoạt truy vấn một lần của CLI.
- [ ] Chạy lại test CLI với daemon giả và CLI dùng chung home. Xác nhận `quota --account wsl --refresh` vẫn gọi Agy WSL, không gọi Codex WSL khi tắt. Bật Codex WSL không gọi Codex Windows hoặc Go. Thử CLI text, JSON, footer ẩn và `forget` hiện có.

### A5 · Agy Windows — rà an toàn độc lập

- [ ] Lập bảng trước và sau khi tắt cho fresh vượt ngưỡng, stale, missing và retired với `block_on_stale_quota` bật/tắt. Giữ nguyên quyết định và lý do của cùng một mẫu tại cùng thời điểm, kể cả khi provider không còn trong báo cáo.
- [ ] Kiểm tra `src/policy.rs::provider_quota`, `provider_quota_unknown`, đường spawn và rotation. Không thay truy vấn SQLite thô bằng danh sách đã lọc. Chứng minh budget của `codex@wsl` không tác động `codex` và ngược lại. Xác nhận tắt không sửa inbox ngân sách hoặc xóa cờ `quota_limited`.
- [ ] Mở rộng `rotation_blocked_provider_fails_before_kill` và fixture WSL trong `tests/rotation_test.rs` (khoảng dòng 748–800). Với giới hạn 95%, WSL ở 95% phải giữ phiên cũ, WSL ở 94% vẫn được yêu cầu handoff dù Windows ở 99%. Thử lại khi WSL chạm ngưỡng sau khi handoff sẵn sàng.
- [ ] Chạy `cargo test --locked --test policy_test --test rotation_test`. Gửi CEO lỗi theo mức độ, file và dòng, cách tái hiện, kết quả trước/sau. Nếu phát hiện đường vượt budget, dừng tích hợp và giao lại người phụ trách sửa, rồi rà lại.

### A6 · CEO — nghiệm thu và bàn giao bản nâng cấp

- [ ] Cập nhật `README.md`, `README_vi.md`, `CHANGELOG.md`, ví dụ có chú thích trong `assets/providers.default.toml`. Nêu khác biệt giữa tắt provider, chu kỳ 0, tự ẩn theo tuổi và xóa bằng forget. Không đóng gói danh sách cá nhân làm mặc định.
- [ ] Trên cùng commit ở Windows và Ubuntu-D, chạy `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`. Ghi số pass, fail, ignored và lỗi nền riêng. Kiểm tra diff và lockfile, không đưa DB, log hoặc file cấu hình cá nhân vào Git.
- [ ] Mô phỏng cấu hình hiện tại trong home tạm với chu kỳ Go bằng 0 và tuổi 8 ngày. Giữ TUI, Board và daemon mở, chạy hai lệnh tắt, refresh, khởi động lại với cùng home, bật từng nguồn. Đối chiếu ảnh hoặc snapshot, JSON, số lần gọi và dữ liệu SQLite. Mọi lệnh chạy bằng binary mới biên dịch và nguồn giả.
- [ ] Ghi handoff tiếp theo trong `.agents/handoff/` với HEAD, phiên bản đề xuất, kết quả hai hệ, rủi ro còn lại và cách hoàn tác. Khôi phục bản sao TOML trước thử nghiệm khi rollback. Binary cũ có thể tiếp tục poll nếu không hiểu khóa mới. Không cần hạ schema. CEO tách quyết định phát hành, cài đặt và thay đổi cấu hình thật khỏi nghiệm thu này.

## Nguồn góp ý và quyết định

- **Agy WSL (Ubuntu-D)** xác định hai nơi cần chặn trong `src/main.rs`, giữ quét phiên và dùng binary giả. Không chọn thêm chu kỳ WSL riêng, đổi mặc định hay xóa dữ liệu bằng `forget` vì cần giữ lịch sử và tương thích.
- **OpenCode thường** (`opencode/deepseek-v4.1-flash-free`) đề xuất sửa TOML giữ chú thích, ghi nguyên tử, lệnh lặp an toàn, nạp lại cấu hình và giữ bản hợp lệ gần nhất. Bổ sung kiểm tra nội dung để tránh bỏ sót khi mtime và độ dài trùng nhau.
- **Agy Windows** chưa trả được nhận xét. Hai lượt qua `agm ask` trả rỗng và báo lỗi, hai lượt trực tiếp hết thời gian. Phần A5 do Codex đối chiếu mã nguồn và test hiện có. CEO cần giao Agy Windows rà độc lập khi hoạt động lại trước khi kết luận đủ ba bên.
