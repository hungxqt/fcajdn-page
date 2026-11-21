# FCAJ UI Refactor: Handoff cho đội agent

Cập nhật: 2026-11-20. Branch làm việc: `fcaj-ui` (từ `main` tại `7fa297d`). Tài liệu này gồm 3 phần: những gì đã xong, trạng thái code hiện tại, và kế hoạch các phase còn lại. Đọc hết phần 0 và 1 trước khi sửa code.

## 0. Quy tắc làm việc (bắt buộc)

- **Account GitHub:** dùng `tmcmanhcuong`. Chạy `gh auth switch --user tmcmanhcuong` trước mọi lệnh `git`/`gh` có remote. Remote: `https://github.com/hungxqt/fcajdn-page.git` (private). Account `cuongxbrain` không thấy repo này.
- **Không push thẳng vào `main`.** Push lên `fcaj-ui` hoặc branch con, rồi mở PR. Dùng lệnh push đầy đủ, ví dụ `git push -u origin fcaj-ui`.
- **Git identity:** máy chưa đặt `user.name`/`user.email`. Khi commit dùng `git -c user.name="Cuong" -c user.email="ctran13904@gmail.com" commit ...`. Không sửa git config.
- **Commit message:** theo conventional commits như lịch sử repo (`feat(ui): ...`, `refactor(ui): ...`).
- **Backend (Loco/Rust) không nằm trong phạm vi.** Đừng sửa `src/`, `migration/`, `config/`. Luật của backend nằm ở `AGENTS.md` gốc (`cargo fmt`, `cargo clippy`, `cargo test`) và không áp cho frontend.
- **Luật UI nằm ở `frontend/AGENTS.md`.** Đọc nó và `docs/UI_DESIGN/DESIGN.md` trước khi viết bất kỳ UI nào.
- **Encoding:** các chuỗi tiếng Việt trong `.tsx` hiển thị lỗi font khi in ra terminal PowerShell của Windows. Đó là lỗi hiển thị của console, không có nghĩa là file hỏng. Không dùng `Set-Content`/`Out-File` PowerShell để sửa file có tiếng Việt. Dùng công cụ sửa file, ghi UTF-8 không BOM, và kiểm tra bằng `git diff` rằng không có dòng tiếng Việt nào bị đổi ngoài ý muốn.
- **Giữ nguyên route hiện có** (ví dụ `/me/participations`, `/me/registrations`, `/admin/review`). Link trong email và vé QR đã dùng chúng. Chỉ đổi tên nhãn hiển thị.

## 1. Đã làm xong

### 1.1 Design system (đã commit, `cb8ee6d` và `dd42af5`)

| Thành phần | Vị trí | Ghi chú |
|---|---|---|
| Spec cho AI | `docs/UI_DESIGN/DESIGN.md` | Front-matter YAML + 8 section chuẩn DESIGN.md + phần Do/Don't, Implementation Stack, Accessibility, QA. `ui designmd audit` ra 13 PASS, 0 FAIL |
| Token (DTCG) | `docs/UI_DESIGN/tokens.json` | Màu, font, thang chữ, spacing, radius, shadow, glass, blur, layout |
| Store của `ui` CLI | `design/` | Đã `ui ds import`. Không sửa tay. Đổi token bằng `ui ds change-token` |
| Soul (Never/Always) | `design/soul.md` | `status: ratified`. Lưu ý: chạy lại `ui ds import` sẽ reset file này về bản nháp, phải khôi phục |
| CSS variables | `frontend/src/styles/tokens.css` | Layer 1 (`--color-*`, `--spacing-*`, `--radius-*`, `--shadow-*`, glass, layout). Layer 2 là alias cũ cho CSS legacy |
| Hướng dẫn cho AI | `frontend/AGENTS.md` | Luật cứng, stack, lệnh verify |
| Logo | `frontend/public/brand/fcaj-danang-logo.svg` và `.png` | Bản gốc user cung cấp, **chưa xử lý viền** (xem 3.1) |

Quyết định đã chốt (đừng đổi nếu không hỏi owner):
- Phong cách monochrome, font Geist, **không có màu thương hiệu**, không gradient, không orb màu. Đỏ chỉ cho lỗi.
- Nút và badge dạng **pill** (`radius.lg` = 9999px). Card, input, menu, dialog bo **6px** (`radius.md`).
- Chữ nhỏ `#737373` chỉ dùng trên nền trắng. Trên nền xám dùng `#525252`. Chữ lỗi dùng `#c10007`, còn `#fb2c36` chỉ cho viền và icon.
- Gap giữa section: 40px desktop, 24px mobile. Container 1280px, trang `/me` 960px. Lưới 12/8/4 cột.
- **Glass** chỉ cho lớp nổi (header, bottom nav, sticky bar, popover, scrim của dialog). Không dùng cho card, bảng, form, QR. Luôn có fallback đặc và tắt blur khi `prefers-reduced-transparency`.
- **Stack mục tiêu:** Tailwind v4 + shadcn/ui (Radix) + `@tanstack/react-table`. User đã chọn hướng này, chấp nhận refactor lớn để code theo component.
- **Bố cục:** Phương án B "Schedule & Action-First" từ file nghiên cứu `Nghiên Cứu Bố Cục FCAJ.docx` (nằm ngoài repo tại `C:\Users\Manh Cuong\Downloads\fcaj\`).

### 1.2 Nghiên cứu và đầu vào

- `C:\Users\Manh Cuong\Downloads\fcaj\Nghiên Cứu Bố Cục FCAJ.docx`: khảo sát 17 sản phẩm, 2 phương án, wireframe, checklist 10 quyết định. Mọi nhận định có URL nguồn trong file. Nguồn chưa được kiểm chứng lại độc lập; xem như tham khảo.
- `C:\Users\Manh Cuong\Downloads\fcaj\layout-research-prompt.md`: prompt đã dùng cho Gemini.
- Skill: `design-os` (router cho CLI `ui`, v0.8.0 cài global qua npm) và `design-os-designer` (quy trình Concept, Build, Check, Hand over, Adjust). Công cụ kiểm tra: `ui ds a11y`, `ui designmd audit`, `ui gate`, `ui token-coverage`, `ui tell-lint`.

## 2. Hiện trạng code frontend (đo ngày 2026-11-20)

- **Stack hiện tại:** React 19, Vite 8, TypeScript, React Router 7, Vitest. **Chưa có Tailwind, chưa có shadcn/Radix.** Icon `lucide-react`. Lịch dùng `@fullcalendar/react`. QR dùng `qr-scanner` và `qrcode.react`.
- **Styling:** CSS thuần. `frontend/src/styles/global.css` (~1.750 dòng), `feedback.css`, `tokens.css`, cộng 3 file CSS theo module (`events-calendar.css`, `check-in.css`, `tickets.css`). Có class tiện ích tự chế (`.flex`, `.gap-3`, `.grid-2`...) dùng ~360 lần.
- **Component dùng chung** ở `frontend/src/components/ui/`: `Alert`, `Button`, `Card`, `Feedback`, `FormFields`, `MarkdownEditorField`, `Modal`, `Pagination`, `SafeMarkdown`, `UserAvatar`. Dùng nhiều: `Button` (~200 chỗ), `Card` (~96), `Modal` (~26).
- **Chưa đồng nhất:** ~29 thẻ `<button>` thô, ~69 `<input>/<select>/<textarea>` thô, ~50 `style={{}}` inline.
- **Modal tự viết** chưa có focus trap, chưa khoá scroll nền, chưa trả focus về nút mở (vi phạm WCAG cần sửa).
- **Trang rất lớn, trộn logic và giao diện:** `admin/ManualEmailModal.tsx` (~1150 dòng), `AdminWaitlistPage` (~1100), `AdminRegistrationDetailPage` (~1085), `AdminSubmissionDetailPage` (~1010), `AdminRegistrationsQueuePage` (~875), `AdminCheckInPage` (~770), `AdminUsersPage` (~760), `AdminEventDetailPage` (~720).
- **Khung ứng dụng:** `components/layout/AppShell.tsx`. Brand là placeholder "EventHub" kèm chữ E. Header có nav Sự kiện / Tham gia của tôi / Quản trị. Admin có sidebar 10 mục phẳng. Chưa có Bottom Nav, chưa có logo thật.
- **Route** (`frontend/src/App.tsx`): public `/events`, `/events/:eventId`, `/events/:eventId/apply`; auth `/login`, `/register`, `/verify-email`, `/forgot-password`, `/reset-password`, `/unsubscribe`, `/account-suspended`; me `/me`, `/me/participations`, `/me/registrations`, `/me/participations/:id/ticket`, `/me/submissions/:id`, `/me/email-change`, `/me/email-ownership`, `/settings/notifications`; admin `/admin/events`, `/admin/events/new`, `/admin/events/:id`, `/admin/events/:id/edit`, `/admin/check-in`, `/admin/registrations`, `/admin/registrations/:id`, `/admin/waitlist`, `/admin/review`, `/admin/submissions/:id`, `/admin/users`, `/admin/users/:id`, `/admin/notifications`, `/admin/settings`, `/admin/health`, `/admin/audit-logs`.
- **Môi trường chưa sẵn sàng:** `frontend/node_modules` chưa đủ (không có `vite`). Chưa chạy được build, test, lint. Backend cũng chưa chạy.
- Đã đổi duy nhất trong CSS cũ: `.btn` dùng `--radius-pill`. Card, input, alert hiện bo 6px do alias `--radius-card`/`--radius-interactive` trỏ về `radius.md`. Chưa ai xem lại giao diện sau thay đổi này.

## 3. Việc còn lại

Mỗi phase kết thúc bằng một PR nhỏ vào `fcaj-ui`. Không gộp nhiều phase vào một PR.

### Phase 0: Chuẩn bị môi trường (chặn mọi phase sau)
1. `cd frontend && npm ci`. Nếu lỗi, ghi lại nguyên văn rồi báo owner.
2. Chạy baseline và lưu kết quả: `npm run lint`, `npm test`, `npm run build`. Mọi lỗi có sẵn phải ghi lại để sau không bị quy cho refactor.
3. Chạy dev server (`npm run dev`) và chụp màn hình các trang chính ở 375 / 768 / 1440px làm ảnh "trước".
4. Xem lại giao diện sau thay đổi bo góc (card/input 6px, nút pill) và liệt kê chỗ vỡ.
5. Push `fcaj-ui` (cần `gh auth switch --user tmcmanhcuong`).

### Phase 1: Tailwind v4 + shadcn/ui
1. Cài `tailwindcss`, `@tailwindcss/vite`, `class-variance-authority`, `clsx`, `tailwind-merge`, `tw-animate-css` (nếu shadcn yêu cầu), Radix packages theo từng component.
2. Cấu hình alias `@/` trong `tsconfig.app.json` và `vite.config.ts`.
3. Sinh `@theme` từ token: `ui tokens compile docs/UI_DESIGN/tokens.json --target tailwind`, đưa vào file CSS entry. Kiểm tra tên biến khớp tên utility (`bg-surface-base`, `text-text-muted`...); điều chỉnh ánh xạ nếu cần nhưng **không đổi giá trị token**.
4. Tailwind preflight có thể xung đột với `global.css`. Giải pháp: dùng `@layer` để preflight nằm dưới `global.css`, hoặc tắt preflight tạm thời, rồi bật khi đã migrate xong. Chạy test và chụp lại để chắc không có thay đổi hình ảnh ngoài ý muốn.
5. `npx shadcn@latest init` với `components.json` trỏ về `frontend/src/components/ui`. **Lưu ý trùng tên:** đã tồn tại `Button.tsx`, `Card.tsx`, `Modal.tsx`... Không ghi đè bừa; xem Phase 2.
6. Thêm font Geist Mono (`@fontsource/geist-mono`) cho ngày giờ và mã vé.
7. Tiêu chí xong: build và test xanh như baseline; không có thay đổi giao diện nhìn thấy được; một component shadcn thử nghiệm render đúng token.

### Phase 2: Primitive components (giữ API cũ, đổi ruột)
Quy tắc: **giữ nguyên props mà các trang đang dùng** để không phải sửa hàng trăm chỗ cùng lúc. Ví dụ `Button` giữ `variant` (`primary | secondary | outline | destructive | destructive-outline`), `size` (`sm | md | lg`), `loading`.
1. `Button`: cài lại bằng shadcn + CVA, pill, đủ 7 trạng thái, focus ring 2px đen.
2. `Card`, `Badge` và `StatusBadge` (6 trạng thái cố định, xem DESIGN.md mục StatusBadge), `Input`, `Textarea`, `Select`, `Checkbox`, `Label`, `FormFields` (giữ API hiện tại).
3. `Modal` thành shadcn `Dialog` (Radix: focus trap, Esc, trả focus, khoá scroll). Giữ prop `open/title/onClose/footer/size`. Thêm `Sheet`, `Drawer` (mobile), `Popover`, `DropdownMenu`, `Tooltip`, `Tabs`, `Accordion`, `Toast` (sonner hoặc shadcn toast).
4. Glass: tạo lớp tiện ích (ví dụ `.glass`, `.glass-strong`) hoặc class Tailwind có `@supports`/`motion-safe`/`prefers-reduced-transparency` đúng như DESIGN.md mục Glass. Chỉ gắn vào Popover, Dropdown, Select content, scrim của Dialog.
5. Thay dần: ~29 `<button>` thô, ~69 input thô, ~50 inline style. Viết codemod hoặc làm tay theo thư mục; mỗi PR một nhóm.
6. Tiêu chí xong: `ui token-coverage` và lint không có raw hex/px mới; Vitest xanh; `Modal` đạt kiểm tra bàn phím (Tab bị khoá trong dialog, Esc đóng, focus về nút mở).

### Phase 3: App shell, logo, điều hướng
1. Xử lý logo (mục 3.1), thay "EventHub" bằng logo trái header (cao 32px desktop, 28px mobile).
2. `TopNav` sticky 52px (48px mobile), glass (`glass.bg`, `blur.lg`, viền dưới hairline). Link: Sự kiện, Nộp bài Speaker, FAQ; phải: Vé của tôi, avatar/auth. Thêm `SkipLink` đầu tiên.
3. `MobileBottomNav` 56px, glass, 4 mục: Trang chủ, Sự kiện, Vé QR, Cá nhân. **Ẩn** trên `/events/:id`, `/events/:id/apply`, `/admin/*`. Trang có Bottom Nav cần đệm đáy (`padding-bottom`) và `scroll-padding-bottom` để focus không bị che (WCAG 2.4.11).
4. Admin: sidebar 220px (drawer ở mobile), gom 10 mục thành nhóm hợp lý; thêm `EventSubNav` ngang khi vào một sự kiện (Tổng quan, Hàng chờ duyệt, Waitlist, Check-in, Submissions, Email, Feedback). Giữ route cũ; sub-nav chỉ là điều hướng hiển thị.
5. Tiêu chí xong: kiểm tra 375/768/1440px; điều hướng bằng phím; Bottom Nav không đè nội dung; test của AppShell (nếu có) cập nhật.

### Phase 4: Trang public
1. **Trang chủ:** hiện `/` chuyển hướng sang `/events`. Quyết định với owner trước: giữ chuyển hướng hay tạo trang chủ riêng (header cộng đồng nén gọn + 3-4 KPI + feed sự kiện + dải CFP + FAQ). KPI phải lấy từ dữ liệu thật hoặc để placeholder gắn nhãn, **không bịa số**.
2. **`/events`:** thay `EventsCalendar` (FullCalendar) bằng `DateGroupedEventList`: cột trái mốc ngày sticky (Geist Mono), cột phải `EventRowCard` viền hairline. Tabs (Sắp diễn ra / Mở CFP / Đã diễn ra), ô tìm kiếm, chip lọc cuộn ngang trên mobile. Đủ trạng thái rỗng, đang tải, lỗi. FullCalendar có thể giữ như chế độ xem phụ hoặc bỏ; hỏi owner trước khi gỡ dependency.
3. **`/events/:eventId`** (hiện 595 dòng): 2 cột desktop (7/5): trái giới thiệu, `AgendaList`, `SpeakerCard`, địa điểm; phải sticky `EventActionCard` (thời gian, địa điểm, `CapacityMeter`, nút Đăng ký, nút Speaker khi CFP mở). Mobile: `StickyRegisterBar` 68px đáy. Nút đổi nhãn theo trạng thái (Đăng ký / Tham gia danh sách chờ / Mở vé QR / Đã đóng).
4. **`/events/:eventId/apply`:** form ngắn, tự điền từ hồ sơ, tối đa 3 câu hỏi tuỳ chỉnh. Luồng Speaker: stepper 3 bước, tự lưu nháp, hạn chót hiển thị GMT+7.
5. Tiêu chí xong: đủ trạng thái hết chỗ, chờ duyệt, bị từ chối, đã diễn ra, huỷ; không còn dùng class CSS cũ ở các trang này.

### Phase 5: Khu vực tài khoản (`/me/*`)
1. Khung một cột tối đa 960px, 4 tab ngang (Vé của tôi, Đăng ký & Bài nộp, Lịch sử, Hồ sơ), ánh xạ vào route hiện có.
2. `ActiveTicketHero`: vé sắp diễn ra ghim trên cùng, QR 220x220 trên nền trắng đặc (có quiet zone ≥16px), mã vé dạng mono, nút Lưu ảnh vé dùng được khi offline. Không dùng glass cho vé/QR.
3. `UpcomingTicketBanner` trên trang chủ khi có vé đã duyệt trong vòng X giờ (xem quyết định mở).
4. Lịch sử tham gia hiển thị trạng thái Đã check-in kèm thời gian (sinh viên cần làm báo cáo OJT).

### Phase 6: Admin
Tách các file lớn trước, rồi mới đổi giao diện, để diff dễ review.
1. Tách logic và UI cho 8 file lớn ở mục 2 (hook, component con). Không đổi hành vi; chạy test sau mỗi file.
2. `DataTable` (TanStack Table + shadcn): lọc, sắp xếp, chọn nhiều dòng, phân trang.
3. `ApprovalSplitWorkbench` cho `/admin/registrations`, `/admin/waitlist`, `/admin/review`: bảng + panel hồ sơ (`ApplicantInspectorPanel`) cố định bên phải trên desktop; thẻ + bottom sheet trên mobile. Phím tắt A (duyệt), W (waitlist), R (từ chối), J/K (di chuyển).
4. `BulkActionBar` (glass, nổi khi chọn nhiều dòng) và `OutboxConfirmDialog`: mọi thao tác duyệt/từ chối/gửi email hàng loạt phải hiện số người nhận, bộ lọc và bản xem trước mẫu email.
5. Check-in (`AdminCheckInPage`): chế độ Standard và Express, tìm thủ công, lịch sử quét, nút tắt "Quét QR" ở đầu trang admin mobile. Cơ chế dự phòng khi mất mạng cần chốt với owner.
6. Tiêu chí xong: thao tác bằng bàn phím trọn vẹn; test hiện có vẫn xanh; ảnh trước/sau cho từng trang.

### Phase 7: Dọn dẹp và nghiệm thu
1. Xoá CSS legacy đã không còn dùng; xoá layer 2 alias (`--bg-*`, `--text-*`, `--space-*`, `--radius-interactive`...) trong `tokens.css` khi không còn tham chiếu (`grep` xác nhận).
2. Chạy toàn bộ: `npm run lint`, `npm test`, `npm run build`, `ui ds a11y --dir ..`, `ui designmd audit ../docs/UI_DESIGN`, và `ui gate` / `ui token-coverage` trên trang đã render.
3. Kiểm tra từng màn hình ở 375 / 768 / 1440px: không cuộn ngang, focus ring thấy rõ, tương phản chữ trên glass ≥ 4.5:1 ở điểm nền tối nhất, giảm chuyển động và giảm trong suốt hoạt động.
4. Cập nhật `DESIGN.md` nếu thực tế buộc đổi (ghi vào mục thay đổi, hỏi owner trước khi đổi giá trị token).

### 3.1 Việc nhỏ cần làm sớm: logo SVG
`fcaj-danang-logo.svg` (2060x508, một nhóm `<g>` với 46 `<path>` tô `#000000`, trace từ ảnh) còn **viền khung** bao quanh và đường kẻ dọc giữa "aws" và phần "first cloud AI journey". Việc cần làm:
1. Xác định path nào là khung ngoài (thường là path trùm toàn bộ viewBox hoặc các cạnh sát mép) và xoá, hoặc cắt `viewBox` để loại viền. Xem kết quả render trước khi chốt.
2. Đổi `fill` sang `currentColor`, bỏ `width`/`height` cố định theo `pt` (chỉ giữ `viewBox`) để co giãn bằng CSS.
3. Xuất bản nền trong cho Open Graph (PNG, 1200x630 trên nền trắng) và favicon.
4. Chưa có bản logo rút gọn cho mobile; hỏi owner xem có không, nếu không thì dùng bản đầy đủ ở chiều cao 28px.

## 4. Quyết định còn mở (hỏi owner, đừng tự chọn)

| # | Câu hỏi | Gợi ý trong nghiên cứu |
|---|---|---|
| 1 | `EventRowCard` có ảnh thumbnail hay chỉ chữ | Chỉ chữ, ngày giờ bằng Geist Mono (hợp monochrome, ít tốn tài nguyên) |
| 2 | Ngưỡng hiện `UpcomingTicketBanner` | 24 giờ hoặc 72 giờ trước sự kiện |
| 3 | Ẩn địa chỉ phòng / link họp online tới khi được duyệt | Có; chỉ hiện quận/thành phố hoặc "Online" trước đó (cần đối chiếu với backend có trả sớm trường này không) |
| 4 | Waitlist: duyệt tay hay tự động theo thứ tự | Duyệt tay kèm xem câu trả lời; kiểm tra backend hiện làm gì |
| 5 | Giữ hay bỏ FullCalendar | Nghiên cứu khuyên danh sách gom theo ngày; lịch tháng là phụ |
| 6 | Có trang chủ riêng thay vì chuyển hướng `/` sang `/events` | Có trang chủ nén gọn, nhưng cần dữ liệu KPI thật |
| 7 | Check-in mặc định Standard hay Express, và cơ chế offline | Cần ý kiến vận hành của ban tổ chức |
| 8 | Có bản logo rút gọn cho mobile không | Hỏi owner |

## 5. Rủi ro đã biết

- **Xung đột CSS** giữa Tailwind preflight và `global.css` khi chạy song song. Chụp ảnh trước/sau từng phase.
- **Thay đổi bo góc** (card/input từ 18-24px xuống 6px) đã có hiệu lực mà chưa ai xem trực quan. Làm Phase 0 bước 4 trước.
- **Các file admin cực lớn:** tách trước khi đổi UI; nếu không, diff không review được.
- **Test hiện có** (`__tests__/`, `*.test.tsx`) có thể phụ thuộc class CSS hoặc cấu trúc DOM của `Modal` và `Button`. Chạy test sau mỗi phase và cập nhật test khi cấu trúc DOM đổi hợp lý.
- **Dữ liệu trong spec và nghiên cứu** (số KPI, số RSVP của sản phẩm khác) chỉ là ví dụ; không đưa vào UI như dữ liệu thật.
- **Backend chưa chạy được** trên máy lúc viết tài liệu này; các luồng cần API (đăng ký, duyệt, check-in) chỉ kiểm tra được bằng test hoặc mock cho tới khi backend lên.

## 6. Cách kiểm tra mỗi PR

```sh
cd frontend
npm run lint && npm test && npm run build
cd ..
ui ds a11y --dir .
ui designmd audit docs/UI_DESIGN
# với trang đã render ra HTML:
ui gate <page.html> --tokens docs/UI_DESIGN/tokens.json
ui token-coverage <page.html> --tokens docs/UI_DESIGN/tokens.json
```

Báo cáo cuối mỗi phase theo mẫu của `design-os-designer`: `EVIDENCE`, `BUILD`, `VALIDATE`, `LOOK` (ảnh ở 375/768/1440px), `NOT_VERIFIED` (screen reader, thiết bị thật, trạng thái chưa dựng). Không ghi "should work" hay "looks right" mà không có số đo hoặc ảnh.
