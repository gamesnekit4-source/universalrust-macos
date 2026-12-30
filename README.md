# UniversalRust for macOS (.dmg)

Нативные универсальные приложения **AniRust**, **SerialRust** и **ReadRust** для **macOS 12+ (Apple Silicon M1–M4 и Intel)** на базе Rust + системного Apple `WKWebView` (без тяжёлого Electron/Chromium).

## Сборка `.dmg` (Apple Silicon + Intel Universal)

### Вариант 1 — Автосборка на реальном Mac через GitHub Actions
Отправьте эту папку в репозиторий `https://github.com/gamesnekit4-source/universalrust-macos`:
```bash
git push -u origin main
```
Через ~6–8 минут GitHub Actions соберёт и опубликует готовые файлы в **Releases → macos-latest**:
- `AniRust-macOS.dmg`
- `SerialRust-macOS.dmg`
- `ReadRust-macOS.dmg`

### Вариант 2 — Сборка локально на любом Mac
```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
bash scripts/build-macos-dmg.sh universal
```
Готовые `.dmg` появятся в папке `dist/`.
