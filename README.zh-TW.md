# claude-sessions

[English](README.md) | **繁體中文**

查看 Claude Code 在某個目錄（含子目錄）的 session 統計，並可在搬移目錄時讓 session 一起跟著走。

![claude-sessions -s 輸出範例](docs/screenshot.png)

## 安裝

需要 Rust 工具鏈（`rustc` + `cargo`，用 rustup 安裝，一次即可）：

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

`cargo install` 會在本機從原始碼編譯，第一次安裝需要一兩分鐘。

```sh
cargo install --git https://github.com/mrhihi/claude-sessions                # 安裝
cargo install --git https://github.com/mrhihi/claude-sessions --tag v0.1.0   # 指定版本
cargo install --git https://github.com/mrhihi/claude-sessions --force        # 升級
```

- 執行檔會放在 `~/.cargo/bin/claude-sessions`（rustup 已把該目錄加入 PATH）。
- 支援 macOS 與 Linux。

### 預編譯執行檔

不需安裝 Rust：到 [Releases](https://github.com/mrhihi/claude-sessions/releases) 頁面下載對應平台的壓縮檔，解壓縮後把 `claude-sessions` 放到 `PATH` 內的資料夾。壓縮檔解開會得到一個資料夾，內含執行檔、授權文件與 README。下面的 `v0.2.0` 請換成你下載的版本。

**macOS Apple Silicon**（`claude-sessions-<tag>-aarch64-apple-darwin.tar.gz`）

```sh
tar xzf claude-sessions-v0.2.0-aarch64-apple-darwin.tar.gz
mkdir -p ~/.local/bin
cp claude-sessions-v0.2.0-aarch64-apple-darwin/claude-sessions ~/.local/bin/
xattr -d com.apple.quarantine ~/.local/bin/claude-sessions   # 執行檔未簽章，解除 Gatekeeper 封鎖
claude-sessions --version
```

若找不到 `claude-sessions`，在 `~/.zshrc` 加一行 `export PATH="$HOME/.local/bin:$PATH"`，再開新的終端機。

**Windows x64**（`claude-sessions-<tag>-x86_64-pc-windows-msvc.zip`），在 PowerShell 執行：

```powershell
Expand-Archive claude-sessions-v0.2.0-x86_64-pc-windows-msvc.zip .
New-Item -ItemType Directory -Force "$HOME\bin" | Out-Null
Copy-Item claude-sessions-v0.2.0-x86_64-pc-windows-msvc\claude-sessions.exe "$HOME\bin\"
# 只需做一次：把該資料夾加入使用者 PATH，然後開新的終端機
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$HOME\bin", "User")
claude-sessions --version
```

執行檔未簽章，第一次執行時 Windows SmartScreen 可能會警告：選「其他資訊」→「仍要執行」。

要驗證下載檔，可與同一個 Release 的 `SHA256SUMS` 比對（macOS：`shasum -a 256 <檔案>`；Windows：`Get-FileHash <檔案>`）。

## 快速開始

```sh
claude-sessions                  # 統計目前目錄（含子目錄）
claude-sessions ~/projects       # 統計指定目錄
claude-sessions -s               # 同時列出每個 session
claude-sessions --all            # 這台電腦上 Claude Code 執行過的所有目錄
claude-sessions --since 7d       # 只看最近 7 天有活動的 session
claude-sessions mv <來源> <目標>   # 搬移目錄並帶著 session
claude-sessions memory           # 查看目前專案的 auto-memory
claude-sessions tui [PATH]      # 互動式瀏覽與管理 session
```

## 指令參考

| 指令 | 用途 |
|---|---|
| `claude-sessions [PATH]` | 統計某目錄（含子目錄）的 session（預設模式）；`--all` 改為統計這台電腦上所有目錄 |
| [`mv`](#mv) | 搬移目錄並帶著 session |
| [`cp`](#cp) | 複製目錄與其 session |
| [`rm`](#rm--clean) | 刪除某目錄的 session |
| [`clean`](#rm--clean) | 刪除目錄已不存在的 session |
| [`doctor`](#doctor) | 找出（並可修復）目錄已不存在所留下的殘留 |
| [`search`](#search) | 搜尋提問與回覆 |
| [`export`](#export) | 把單一 session 輸出成 Markdown 或 JSON |
| [`memory`](#memory) | 查看、編輯、刪除、複製、匯出專案的 auto-memory |
| [`tui`](#tui) | 互動式介面 |

### 全域選項

所有指令都可使用。

| 選項 | 說明 | 預設 / 可用值 |
|---|---|---|
| `--color <WHEN>` | 輸出上色 | `auto`（預設）、`always`、`never` |
| `--claude-dir <DIR>` | 要讀寫的 Claude 設定目錄 | `~/.claude` |
| `-h`, `--help` | 顯示說明 | |
| `-V`, `--version` | 顯示版本 | |

- `--color auto` 只在 stdout 是終端機、未設定 `NO_COLOR`、且 `TERM` 不是 `dumb` 時上色。
- 錯誤會在 stderr 印出 `error: …`，結束碼為 1。

### 時間格式

`--since` 與 `--older-than` 使用同一套格式。

| 格式 | 範例 | 意義 | 可用於 |
|---|---|---|---|
| `Nh` | `12h` | N 小時前 | `--since`、`--older-than` |
| `Nd` | `7d` | N 天前 | `--since`、`--older-than` |
| `Nw` | `2w` | N 週前 | `--since`、`--older-than` |
| `YYYY-MM-DD` | `2026-01-31` | 該日 00:00 UTC | 僅 `--since` |

其他格式一律報錯。

### 統計（預設模式）

```sh
claude-sessions [PATH] [選項]
```

| 選項 | 說明 | 預設 / 可用值 |
|---|---|---|
| `PATH` | 要統計的目錄（含子目錄），不必實際存在 | `.` |
| `-s`, `--sessions` | 同時列出每個 session | 關 |
| `--json` | 以 JSON 輸出整份報告 | 關 |
| `--since <AGE\|DATE>` | 只保留最後活動時間不早於截止點的 session；總計會重算，沒有 session 的目錄會被略過 | 全部 |
| `--sort <KEY>` | 排序目錄（及目錄內的 session） | `path`、`size`、`tokens`、`messages`、`last-used`；預設 `path` |
| `--limit <N>` | 只顯示前 N 個目錄（不截斷 session） | 全部 |
| `-x`, `--exclude <NAME>` | 額外排除此名稱的目錄，可重複使用 | 無 |
| `--no-default-excludes` | 取消預設排除（`-x` 指定的仍然有效） | 關 |

- 除了 `path` 之外，所有 `--sort` 都是由大到小。
- `MEM` 欄是該專案的 auto-memory 檔案數（JSON 為 `memory_files`）。只有 memory、沒有 session 的目錄也會列出（`--since` 會把它們濾掉）。
- `Skills` 行統計 skill 使用次數：Skill tool 呼叫，加上載入了 skill 的 `/名稱` 指令（`/clear` 等內建指令不算），包含該 session 的 subagent。`-s` 會列在每個 session 下方；JSON 的每個 session 與總計都有 `skills`。
- 預設排除：`.git node_modules target .venv venv __pycache__ .idea .vscode dist build .next .cache`

```sh
claude-sessions --sort tokens --limit 5 --since 30d
claude-sessions -x vendor -x third_party
claude-sessions --json -s > report.json
```

### mv

搬移目錄並帶著 session。

```sh
claude-sessions mv <來源> <目標> [選項]
```

| 選項 | 說明 |
|---|---|
| `--dry-run` | 只預覽，不做任何變更 |
| `--no-move-files` | 目錄已手動搬過，只補搬 session；`目標` 必須已存在 |
| `--force` | 即使 Claude Code 的工作目錄在 `來源` 或 `目標` 之內也照常執行 |

會變更的項目：

- 搬移實體目錄。
- 改名 `~/.claude/projects/` 下對應的資料夾，資料夾內的 auto-memory（`memory/`）跟著走；只有 memory、沒有 session 的資料夾也會搬。
- 改寫 session jsonl 內的目錄欄位：`cwd`、`relocatedCwd`、`projectPath`、`live_cwd`、`workingDirectory`、`realParentDir`（工具輸入輸出與訊息內文屬於歷史，不會動）。
- 改寫 `history.jsonl` 與 `~/.claude.json`（兩者會先備份，見[備份](#備份)）。

以下情況會拒絕：

| 情況 | 處理方式 |
|---|---|
| `來源` 不是目錄 | 檢查路徑（若已不存在，會自動只搬 session，等同 `--no-move-files`） |
| `目標` 已存在 | 換一個路徑（`--no-move-files` 則要求它必須存在） |
| `目標` 在 `來源` 之內，或兩者相同 | 換一個路徑 |
| 有 Claude Code 程序在 `來源` 或 `目標` 之內（會列出） | 先結束那些 session，或加 `--force` |

- 與 `/bin/mv` 一致：`目標` 若是既有目錄，`來源` 會被搬進去（`mv proj ..` → `../proj`）；否則 `目標` 就是最終路徑，也就是改名，名稱改變時會印出提示。`目標` 含 `\` 會被拒絕（未加引號的 `\` 會被 shell 吃掉，`GSSCLI\GSSDRIVE` 會變成 `GSSCLIGSSDRIVE`）。
- 更新後會用 Claude `/resume` 查找 session 的方式複驗（資料夾名稱由新路徑算出、紀錄的目錄），不一致就報錯。若目錄搬完後有步驟失敗，錯誤訊息會印出可完成後續的 `--no-move-files` 指令。
- 在工具之外改名而被遺留的 session 會在 `doctor` 中顯示為孤兒；若同層只有一個相近名稱的目錄，會一併列出可能的新位置。
- `--dry-run` 也會提醒：若有 Claude Code 在執行，真正執行時會被擋下。
- 結束時會印出 `undo:` 一行。要還原搬移，反向再跑一次 `mv`（`claude-sessions mv <目標> <來源>`），資料夾、`cwd` 紀錄與 history 都會精確還原。

### cp

複製目錄與其 session，原本的不動。

```sh
claude-sessions cp <來源> <目標> [選項]
```

| 選項 | 說明 |
|---|---|
| `--dry-run` | 只預覽 |
| `--no-copy-files` | 目錄已手動複製，只複製 session |

- 路徑錯誤的規則與 `mv` 相同，另外不可複製到自己身上。
- 目錄以系統的 `cp -a` 複製。
- 只有複本的 `cwd` 會改成新路徑，原本的仍指向 `來源`。
- auto-memory 會一起複製（包含只有 memory 的資料夾）。
- 不會動 `history.jsonl` 與 `.claude.json`，所以 Claude 會重新詢問是否信任新目錄。
- 沒有 `--force`，也不檢查 Claude 是否正在執行。

### rm / clean

永久刪除 session。兩者只差在目標範圍。

```sh
claude-sessions rm <PATH> [選項]   # PATH 及其子目錄對應的專案
claude-sessions clean [選項]       # 目錄已不存在的專案
```

| 選項 | 說明 |
|---|---|
| `--older-than <AGE>` | 只刪最後活動早於截止點的 session（`12h`、`30d`、`2w`）。不加則整個專案資料夾都刪。 |
| `--dry-run` | 印出計畫後停止 |
| `-y`, `--yes` | 略過 `[y/N]` 確認 |
| `-i`, `--interactive` | 逐個資料夾詢問：`y` / `n` / `a`（全部）/ `q`（離開）。不可與 `-y` 併用。 |
| `--purge-config` | 一併清理 `history.jsonl` 與 `.claude.json`（見下方） |
| `--keep-memory` | 刪整個資料夾時保留 `memory/`（以及該專案的 `.claude.json` 項目與 history 行，好讓 memory 仍能對應到目錄） |
| `--force` | 略過 Claude 執行中的檢查 |

安全規則：

- 沒加 `-y` 時會先詢問確認。
- 若 Claude Code 正在受影響的目錄執行會拒絕（`--force` 可強制）。
- 資料夾含自動記憶時，計畫會顯示 `(+N memory file(s))`；加 `--keep-memory` 則顯示 `(N memory file(s) kept)`。
- 只有 memory、沒有 session 的資料夾不會被 `rm` / `clean` 刪除；要刪 memory 請用 [`memory rm`](#memory)。

除了 transcript，還會刪除：

| 會刪除 | 不會動 |
|---|---|
| `file-history/<id>`、`session-env/<id>`、`tasks/<id>`、`debug/<id>`（存在時） | `plans/`、`shell-snapshots/`（它們無法對應到某個 session） |

`--purge-config`：

- 預設不動 `history.jsonl` 與 `.claude.json`，因為那是你的提示詞歷史。
- 加上此旗標會移除對應的 `history.jsonl` 行。
- `.claude.json` 的專案項目只在整個資料夾被刪時才移除（搭配 `--older-than` 的部分刪除不會動）。
- 兩個檔案都會先備份（見[備份](#備份)）。
- 需要先關閉 Claude Code（`--force` 可強制）。

```sh
claude-sessions rm ~/old-project --dry-run
claude-sessions rm ~/projects --older-than 30d -i
claude-sessions clean -y --purge-config
```

### doctor

找出已不存在的目錄與 session 留下的殘留。

```sh
claude-sessions doctor [--json]
claude-sessions doctor --fix [--delete] [--dry-run] [-y] [--force]
```

| 選項 | 說明 | 需搭配 `--fix` |
|---|---|---|
| `--json` | 機器可讀的診斷結果（與 `--fix` 併用時會被忽略） | 否 |
| `--fix` | 移除失效的 `history.jsonl` 行與 `.claude.json` 項目（會先備份） | |
| `--delete` | 另外**永久刪除**硬碟上的殘留檔案 | 是 |
| `--dry-run` | 印出計畫後停止 | 是 |
| `-y`, `--yes` | 略過 `[y/N]` 確認 | 是 |
| `--force` | Claude Code 執行中仍照常執行（只在需要編輯紀錄時才檢查） | 是 |

`doctor` 會回報：

- 目錄已不存在的 session 資料夾（提示：`mv <舊> <新> --no-move-files` 或 `doctor --fix --delete`）。
- 失效的 `history.jsonl` 項目與失效的 `.claude.json` 項目。
- 沒有 transcript 的 per-session 資料（`file-history`、`session-env`、`tasks`、`debug`）。
- `projects/` 底下完全沒有 transcript 的資料夾（無從得知原本的工作目錄）。
- 只剩記憶檔的資料夾（僅作提示）。

兩個層級：

| 指令 | 移除內容 | 還原 |
|---|---|---|
| `doctor --fix` | 只移除失效紀錄，硬碟上的檔案不動，結束時會列出仍留著的項目 | 備份可完整還原 |
| `doctor --fix --delete` | 另外**永久刪除**目錄已不存在的 session 資料夾、沒有 transcript 的 per-session 資料、空的專案資料夾 | 無法從備份還原 |

- `clean` 是針對 session 資料夾的較窄工具（有 `--older-than`、`-i`、`--purge-config`）。
- 永遠不會刪：
  - 含有自動記憶的專案資料夾（`memory/` 內有檔案，請用 `claude purge <path>`）。
  - `plans/` 與 `shell-snapshots/`。
  - 名稱不像 session id 的項目。
  - 最近 24 小時內動過的東西。
  - `sessions/*.json` 內記錄的 session 資料。

### search

搜尋提問與回覆的文字。

```sh
claude-sessions search <KEYWORD>... [選項]
```

| 選項 | 說明 | 預設 |
|---|---|---|
| `<KEYWORD>...` | 一或多個字面子字串（不是正規表示式）；訊息須全部包含才算符合 | |
| `-i`, `--ignore-case` | 不分大小寫 | 區分大小寫 |
| `--path <DIR>` | 只搜尋此目錄及其子目錄的 session | 所有專案 |
| `--limit <N>` | 比對到 N 則訊息後停止 | `20` |
| `--no-memory` | 不搜尋 auto-memory 檔案 | 會搜尋 |

- 關鍵字以空白分隔。要搜尋含空白的片語，在 shell 引號內再加雙引號：`search '"foo bar"'`。
  - `search "foo bar"` 是兩個關鍵字（`foo` 與 `bar` 出現在訊息任何位置即可），不是片語。
- 先印出 `Memory` 區塊：每個包含全部關鍵字的 memory 檔一筆（檔名、目錄、第一個含第一個關鍵字的行），也計入 `--limit`。
- 搜尋範圍與 `export` 相同，包含 `[tool: …]` 行。
- 每個 session 會印出 8 碼 id、標題與目錄。
- 每個命中會印出角色、`YYYY-MM-DD HH:MM` 與片段（該訊息第一個含第一個關鍵字的行，每個關鍵字都會標示）。
- 結尾會顯示 `N match(es) in M session(s)`（有 memory 命中時再加上 `and K memory file(s)`）；若提早停止會提示調高 `--limit`；沒有結果則顯示 `(no matches)`。

### export

輸出單一 session。

```sh
claude-sessions export <ID> [選項]
```

| 選項 | 說明 | 預設 / 可用值 |
|---|---|---|
| `<ID>` | 完整 session id 或唯一的前綴。前綴不唯一時會列出最多 5 個候選。 | |
| `--format <FMT>` | 輸出格式 | `md`（預設）、`json` |
| `-o`, `--output <FILE>` | 寫入檔案 | stdout |

包含與略過的內容：

| 包含 | 略過 |
|---|---|
| 使用者與助理的文字；`[tool: Name] <第一個參數>` 行；`[image]` 標記 | thinking 區塊、工具結果、subagent（sidechain）訊息、meta 訊息 |

- 共用同一個 message id 的連續助理行會合併成一個回合。
- Markdown 以標題開頭，接著是 Session、Directory、Time (UTC)、Models、Skills 幾行；每個回合是 `## User|Assistant · 時間戳`。
- JSON 格式為 `{session, directory, turns[]}`，每個回合有 `role`、`timestamp`、`model`、`text`。

### memory

管理 Claude Code 的 auto-memory：`~/.claude/projects/<專案>/memory/` 下的 `MEMORY.md` 索引（每則記憶一行，每次對話開頭都會載入）與每則記憶的 Markdown 檔。

```sh
claude-sessions memory [PATH] [--all] [--json]          # 列出 memory
claude-sessions memory show [NAME] [--path DIR]         # 印出內容（預設 MEMORY.md）
claude-sessions memory edit [NAME] [--path DIR]         # 用編輯器開啟（預設 MEMORY.md）
claude-sessions memory rm <NAME>... [--path DIR] [--dry-run] [-y] [--force]
claude-sessions memory cp <SRC> <DST> [NAME...] [--dry-run] [--force]
claude-sessions memory export [PATH] [--format md|json] [-o FILE]
```

| 指令 | 說明 |
|---|---|
| `memory` | 列出檔名、類型（frontmatter 的 `type`）與說明。`--all` 列出所有專案，`--json` 輸出 JSON。 |
| `show` / `edit` | `NAME` 可以是檔名、去掉 `.md` 的檔名、frontmatter 的 `name`，或其唯一前綴。編輯器依序用 `$VISUAL`、`$EDITOR`、`vi`（Windows 為 `notepad`）。 |
| `rm` | 刪除檔案，並移除 `MEMORY.md` 中連到它的索引行（`MEMORY.md` 先備份，見[備份](#備份)）。會先詢問；Claude Code 在該專案執行中時拒絕（`--force` 可強制）。 |
| `cp` | 把 memory 從 `SRC` 的專案複製到 `DST` 的專案，並把索引行加進目標的 `MEMORY.md`。不給 `NAME` 就複製全部；目標已有同名檔案時拒絕（`--force` 覆寫）。 |
| `export` | 把整個專案的 memory 輸出成一份 Markdown 或 JSON。 |

- 哪個專案：Claude 以 **git repo 根目錄**決定 memory 資料夾，所以子目錄與 worktree 共用同一份。`PATH` / `--path`（預設目前目錄）會先找它的 git 根目錄，找不到就往上找最近一個有 memory 的目錄。
- `memory cp` 的目標若尚無資料夾，會依目標的 git 根目錄（沒有就用 `DST` 本身）建立。
- 若 `~/.claude/settings.json` 設了 `autoMemoryDirectory`，memory 會在別處；本工具只管 `projects/*/memory`，會印出提示。

```sh
claude-sessions memory --all
claude-sessions memory show feedback-history
claude-sessions memory rm old-note --dry-run
claude-sessions memory cp ~/proj-a ~/proj-b coding-style
claude-sessions memory export -o memory.md
```

### tui

```sh
claude-sessions tui [PATH]
```

- 需要終端機（stdin 與 stdout）。
- TUI 時間依系統本地時區顯示。各清單分別記住排序；原本順序為專案最近使用優先、session 由新到舊、memory 索引檔優先。
- 每秒在背景更新 session 數、訊息數、大小、最後使用時間與 memory 檔數；保留游標、勾選與閱讀位置。選單、輸入及確認視窗開啟時暫緩更新；`r` 仍可手動重新載入。
- `PATH`：只顯示位於該目錄（含子目錄）的專案（預設：所有專案）。
- 列出所有專案（孤兒以紅色標示；`MEM` 欄為 memory 檔數，只有 memory 的專案也會列出），按 `Enter` 開啟該目錄的選單：查看 sessions、查看 memory、在該目錄開 shell 或 Claude Code、或離開並 `cd` 過去。`→` 直接進入 sessions（`SKILLS` 欄為 skill 使用次數）；session 可開啟閱讀，標題列會列出用過的 skill。
- `--cd-file FILE`：「離開並 cd」把選到的目錄寫到這個檔案（預設在離開 TUI 後印到 stdout）。
- 支援 `--claude-dir` 與 `--color`。
- 以 `--no-default-features` 建置可不含 TUI（及其 `ratatui` 依賴）。

| 按鍵 | 動作 |
|---|---|
| `↑` `↓` / `j` `k` | 移動 |
| `PgUp` `PgDn` | 移動 10 列（閱讀時為一頁） |
| `g` `G` / `Home` `End` | 第一列 / 最後一列 |
| `Space` | 勾選並往下移（閱讀時為下一頁） |
| `a` | 全選 / 全不選 |
| `Enter` | 專案：選單（`s` 看 sessions、`m` 看 memory、`h` 在該目錄開 shell — `exit` 回到列表、`c` 在該目錄開 Claude Code — 離開後回到列表、`x` 離開並 cd）；session / memory 列表：閱讀 |
| `→` | 開啟專案的 sessions，或閱讀 session |
| `M` | 開啟游標所在專案的 auto-memory（專案列表），或目前專案的 memory（Sessions 檢視） |
| `S` | Memory 檢視：切到該專案的 sessions |
| `Esc` / `←` | 返回（最上層的 `Esc` 先清除過濾，再按則離開；`←` 不會離開） |
| `/` | 過濾（`Enter` 確認，`Esc` 清除）；在 Sessions 檢視按 `Enter` 也會列出訊息內文符合的 session。閱讀時：在內文中尋找（`Enter` 保留，`Esc` 清除） |
| `n` / `N` | 閱讀時：跳到下一個 / 上一個符合處 |
| `F` | 搜尋訊息內文與 auto-memory：在專案列表搜尋所有專案，在 Sessions / Memory 檢視只搜尋該專案。結果邊找邊列出；`Enter` 開啟 session 並捲到符合的訊息（或開啟 memory 檔），關鍵字會標示出來；`Esc` 停止搜尋並返回 |
| `o` | 只看孤兒 |
| `s` | 開啟目前清單的排序選單：↑↓ 選欄位；`a` 升冪、`d` 降冪、`o` 原本順序；Enter 套用、Esc 取消 |
| `d` | 刪除已勾選的列（沒勾選就是游標所在列）；`y` 確認，`n` / `Esc` 取消，`p` 切換 `--purge-config` |
| `m` / `c` | 搬移 / 複製專案目錄（詢問目標路徑，執行 `mv` / `cp` 後等待 `Enter`） |
| `e` | Sessions 檢視：把 session 匯出成 Markdown（預設檔名 `<id>.md`）；Memory 檢視或閱讀 memory 時：用 `$EDITOR` 編輯該檔 |
| `x` | Memory 檢視：把整個專案的 memory 匯出成 Markdown（預設檔名 `<目錄名>-memory.md`） |
| `r` | 重新載入 |
| `?` | 顯示目前頁面的按鍵（在專案列表會一併列出 `Enter` 選單的操作） |
| `q` / `Ctrl-C` | 離開 |

- 標題列會顯示游標位置：`n/總數` 與游標所在專案（或 session / memory 檔）的完整路徑，太長時從左邊截掉。
- 從專案的 sessions 或 memory 返回時，游標會回到原本那個專案。
- 搜尋字以空白分隔關鍵字；`"兩個 字"` 視為一個片語。輸入全為小寫時不分大小寫，含大寫字母時區分（smart case）。
  - `F`：同一則訊息（或同一個 memory 檔）須包含所有關鍵字。搜尋在背景進行，最多 1000 筆。
  - Sessions 過濾：標題 / ID 仍以輸入的整串文字比對，且一律不分大小寫；按 `Enter` 後，若某則訊息包含所有關鍵字，該 session 也會列出。
  - 閱讀中尋找：每個關鍵字各自標示；標題列的 `k/N` 表示目前位於 N 個含符合處的行中的第 k 個。
- Memory 檢視的 `d` 會刪除勾選的 memory 檔並移除其索引行（同 `memory rm`）；`p` 在此不適用。
- 程式無法改變父 shell 的目錄，所以 `x` 是把路徑交回來。把下面函式加進 `~/.zshrc` / `~/.bashrc` 就能真的 `cd`：

  ```sh
  cs() { local f; f=$(mktemp) || return; claude-sessions tui --cd-file "$f"; [ -s "$f" ] && cd "$(cat "$f")"; rm -f "$f"; }
  ```

- 用 `h` 開出的 shell（以及用 `c` 開出的 Claude Code）會帶有 `CLAUDE_SESSIONS_TUI=1`，可用來在提示字元標示目前在 TUI 之下。
- 若 Claude Code 正在受影響的目錄執行，刪除會被拒絕；開啟 `--purge-config` 時，只要有任何 Claude Code 在執行就會拒絕。

## 與 `claude purge` 的分工

`claude purge` 會整個移除一個專案，本工具處理它沒涵蓋的情境。

| | `claude purge [path]` | `claude-sessions` |
|---|---|---|
| 範圍 | 一個專案的所有資料（transcripts、file history、`history.jsonl` 中該專案的行與 `.claude.json` 項目）；`--all` 清掉每個專案 | 只處理你選定的部分 |
| 孤兒 | 找不到 | `doctor` 可找出 |
| 只刪舊 session | 不行 | `--older-than` |
| 提示詞歷史 | 會移除 | 預設保留，加 `--purge-config` 才移除 |
| Claude Code 執行中 | | 拒絕動作 |

要把某個專案完全移除，用 `claude purge <path>` 就對了。

## 備份

`mv`、`rm`/`clean --purge-config`、`doctor --fix` 在改寫 `history.jsonl` 或 `~/.claude.json` 之前，以及 `memory rm`/`cp` 在改寫 `MEMORY.md` 之前，會先把檔案複製到同一個資料夾。

- **檔名**：`<原檔名>.claude-sessions-<UTC 時間>.bak`，例如 `history.jsonl.claude-sessions-20261008T083342Z.bak`。
- **不會覆蓋**：檔名專屬於本工具。
- **保留數量**：每個檔案只保留最新 3 份。
- **一般的 `*.bak`**（其他工具或本工具舊版留下的）不會被動到，也不會被計入。

備份能還原什麼：

| 指令 | 把備份複製回原檔會… |
|---|---|
| `doctor --fix` | …完整還原：只移除了失效紀錄，沒有刪任何 session。 |
| `rm` / `clean --purge-config` | …只能找回「被移除了什麼」的**紀錄**。session 本身已永久刪除，還原的 history 行會指向已不存在的對話。 |
| `memory rm` / `cp` | …可還原 `MEMORY.md` 的索引行。被 `memory rm` 刪掉的檔案無法找回。 |
| `mv` | …光靠備份不夠：session 檔裡被改寫的 `cwd` 與改名的資料夾沒有備份。請改用 `claude-sessions mv <新> <舊>` 還原。 |

## 發行（維護者）

```sh
cargo xtask version              # 目前版本、最新 tag、建議的下個版本
cargo xtask release 0.2.0 -n     # 乾跑：執行所有檢查，不做任何變更
cargo xtask release 0.2.0        # 更新 Cargo.toml、commit、建立 v0.2.0 tag 並推送
cargo xtask publish              # 建置 release 執行檔（target/release）
cargo xtask publish --install    # ...並安裝到 ~/.cargo/bin
cargo xtask clean                # 清除建置產物（cargo clean）
```

推送 tag 會觸發 `.github/workflows/release.yml`，建置 macOS Apple Silicon 與 Windows 執行檔並附加到 GitHub Release。加上 `-y` 可略過確認提示。
