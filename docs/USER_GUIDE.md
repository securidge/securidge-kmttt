# KMttt Desktop user guide

> **KMttt is a non-commercial personal project by Kwangmo Kim (김광모).** It is not a product of any employer or organization, it is distributed free of charge, and it comes with no warranty. The source code is licensed under MIT or Apache-2.0 (see [License and "non-commercial"](#license-and-non-commercial)).

KMttt Desktop lets you **run several AI coding agents (Claude Code, Codex, …) side by side and watch them in one window**. You can use it with the mouse, without learning terminal commands or key bindings, and it asks a person before an agent does something risky.

[한국어 가이드](USER_GUIDE.ko.md) · [README](../README.md) · [Security review](SECURITY-REVIEW.md)

## Contents

1. [Install](#1-install)
2. [First run](#2-first-run)
3. [A tour of the window](#3-a-tour-of-the-window)
4. [Common tasks](#4-common-tasks)
5. [Working with AI agents](#5-working-with-ai-agents)
6. [Answering approval requests](#6-answering-approval-requests)
7. [AI usage: what is left and when it resets](#7-ai-usage-what-is-left-and-when-it-resets)
8. [Control center and audit log](#8-control-center-and-audit-log)
9. [Settings](#9-settings)
10. [Keyboard shortcuts](#10-keyboard-shortcuts)
11. [Glossary](#11-glossary)
12. [Troubleshooting](#12-troubleshooting)
13. [Uninstall](#13-uninstall)
14. [What the app does and does not do (security)](#14-what-the-app-does-and-does-not-do-security)

## 1. Install

Download the file for your computer from [Releases](https://github.com/securidge/securidge-kmttt/releases).

| Computer | File | How |
| --- | --- | --- |
| Windows (recommended) | `kmttt-desktop-windows-x86_64-setup.exe` | Double-click → read the notice (personal, non-commercial project) and accept → Next → Install → Finish. No administrator rights needed (installs for your account only). |
| Linux | `kmttt-desktop-linux-x86_64.deb` | `sudo apt install ./kmttt-desktop-linux-x86_64.deb` |
| macOS (Apple Silicon) | `kmttt-desktop-macos-aarch64.app.zip` | Unzip and move to Applications. For the warning on first open, see the macOS item below. |

- **About code signing**: KMttt executables are not OS code-signed (no Windows Authenticode, no Apple Developer ID signing or notarization), so Windows or macOS may warn on first launch. You check that a file is genuine with the minisign signature and build provenance below.
- **Windows SmartScreen prompt**: choose More info → Run anyway. You can verify the file first as shown below.
- **macOS "cannot be opened" warning (Gatekeeper)**: on macOS 15 Sequoia or later, open the app once, choose Done on the warning, then go to System Settings → Privacy & Security, click Open Anyway near the bottom and enter your password. Since macOS 15, Control-click → Open no longer bypasses the warning ([Apple developer news](https://developer.apple.com/news/?id=saqachfa)). On macOS 14 or earlier, Control-click (right-click) the app in Finder → Open. For the command-line tool (`kmttt-macos-*`), run `xattr -d com.apple.quarantine <file>` and `chmod +x <file>` on a file you have verified.
- **Verify a download (optional)**: `SHA256SUMS.txt` (the hash of every file) and its signature `SHA256SUMS.txt.minisig` are on the release page.
  Check the list with `minisign -Vm SHA256SUMS.txt -P RWSsN6lcjx/Hn8RG/c/tAQnOC1Xk3A2fOCuRT5mhX7LwEZzT9nYuU80E`, then compare the file hash with `Get-FileHash <file>` (Windows) or `sha256sum -c --ignore-missing SHA256SUMS.txt`.
  With the GitHub CLI, `gh attestation verify <file> --repo securidge/securidge-kmttt` also checks that the file was built by this repository's release workflow (SLSA build provenance).
- **Command-line tool only**: download the one `kmttt-<os>-<cpu>` file. KMttt Desktop already includes it.
- Installing adds `KMttt Desktop` (the window app) and `kmttt` (the server and command-line tool), plus a **KMttt Desktop** shortcut on the desktop and in the Start menu.
- To upgrade, run the new installer. If a KMttt server is running it asks first, because the server and open terminals will be stopped.

## 2. First run

Double-click **KMttt Desktop**. The server starts by itself and a four-step setup appears. Reopen it any time from Help → Show the first-run setup again.

![First-run setup](images/desktop/wizard.png)

1. **Language** — Korean or English. The notice at the top says this is a non-commercial personal project.
2. **Isolation level** — how much of this computer an agent can reach. The table shows what each level actually blocks on this computer (see [Isolation levels](#isolation-levels)).
3. **Project folder** — the first terminal pane opens there.
4. **First AI agent** — Claude Code (or Codex, if Claude Code is not installed) is already selected. Click [Done] and KMttt types its command (`claude`, `codex`) into the new pane as soon as the shell prompt appears. Skip if you want an empty shell.

## 3. A tour of the window

![Main window: workspace list, AI usage, four agent panes and the approval banner](images/desktop/main.png)

| Where | Name | What it does |
| --- | --- | --- |
| Top | Menu | File · Workspace · Panes · AI agents · Security · View · Settings · Help. Every feature is here. |
| Below it | Toolbar | [Launch agent] [Workspace] [Tab] [Split left/right] [Split top/bottom] (icons), and on the right [Command palette] [? Guide] [⚙ Settings] |
| Top banner | Alerts | What needs you now: approval requests, agents waiting for input, low remaining usage, a lost connection. For an approval request it shows the seconds left before automatic denial and [Allow once] (Alt+Y) [Deny] (Alt+N) [Details]. In a narrow window the shortcut hints hide, button labels get shorter, and clicking the request text opens the Approvals tab. |
| 💡 line | Suggested next step | When there is no alert, a one-line hint for the current situation with a button to act on it (for example "This workspace has no AI agent" → [Launch agent]). ✕ hides it. |
| Top left | Workspaces | Your projects. Click to switch; right-click to rename or close. |
| Bottom left | AI usage | How much Claude and Codex usage is left and **when it resets**, with [Show current token usage] below ([section 7](#7-ai-usage-what-is-left-and-when-it-resets)). Collapse the sidebar with « or Ctrl+B. |
| Center | View tabs | Terminal · Control center · Approvals · Audit log |
| Above the panes | Tabs and pane info | The workspace's tabs, the selected pane's program and isolation level, pane buttons (split, enlarge, close) |
| Top of each pane | Pane title row | Name, kind and state of the pane, its protection status (**Protection: full, partial or none**; click for the reasons), account (👤), progress reported by the agent (▶), file conflicts (⚠ Conflict), and split, enlarge, ⋯ and close buttons. When the pane is narrow, indicators fold to icons by priority or move into the **⋯ menu**, and the enlarge, ⋯ and close buttons always stay. The server leaves one row for it so it never covers terminal text. |
| Bottom | Status bar | Left: credit (Kwangmo Kim · non-commercial personal project). Middle: how many panes are waiting for you, working and idle (the waiting chip cycles through the waiting panes, the others go to the first pane in that state). Right: connection, isolation level, version. In a narrow window the credit and connection details get shorter and the waiting chip always stays. |

When there is no alert, the same row shows a **💡 Suggested next step** line.

![💡 Suggested next step line: suggests Launch agent in a workspace without agents](images/desktop/tip.png)

Press **[? Guide]** (F1) for getting started, how-tos, shortcuts, a glossary, and about/uninstall. If you know what you want to do but not where it is, press **[Command palette]** (Ctrl+Shift+P) and type "split", "approve", "usage", … Type an agent name or kind, or a workspace name ("cc-1", "codex"), to jump straight to that pane or workspace.

![Command palette: panes found with "codex" (agent name, kind and workspace) and commands](images/desktop/palette.png)

When several agents wait for input or approval, **[Go to the next waiting agent]** (Ctrl+Shift+J) or the **Waiting for you** chip in the status bar visits them one by one.

If a narrow pane header cannot show all its indicators, press **⋯**. The folded indicators (protection, session flow, …) come first, followed by the same items as the pane's right-click menu.

![The ⋯ menu of a narrow pane header: folded protection and session flow indicators and the pane menu](images/desktop/pane-menu.png)

If menu, banner and dialog text is too small, raise **Interface text size** (90-150%) in the View menu or Settings > General. It is separate from the terminal font size (Ctrl+= / Ctrl+-).

![Guide — how do I](images/desktop/guide-tasks.png)

## 4. Common tasks

| To do this | Do this | Shortcut |
| --- | --- | --- |
| Open a project | [+ New workspace] → [Browse…] → pick an isolation level → [Create] | Ctrl+Shift+N |
| Launch an agent | Shell pane header [▶ Claude] / [▶ Codex], or [Launch agent] → pick the agent → [Start] | Ctrl+Shift+A |
| Split the screen | [Split left/right] / [Split top/bottom], or right-click a pane | Alt+Shift+= / Alt+Shift+- |
| Resize panes | Drag the line between two panes (double-click to split evenly) | Ctrl+Alt+= / Ctrl+Alt+- |
| Make all panes the same size | [Pane] menu or right-click a pane | Ctrl+Alt+0 |
| Move a pane | Drag its title row onto another pane: the center swaps the two, an edge places it on that side, Esc cancels | Swap with the neighbor: Ctrl+Alt+Shift+arrow |
| Enlarge one pane | ⤢ in the title row or double-click the title row; again to restore | Ctrl+Shift+Z |
| Close a pane | ✕ in the pane info line → [Close pane] | Ctrl+Shift+W |
| New tab | [+] in the tab line | Ctrl+Shift+T |
| Copy and paste | Drag to select → Ctrl+Shift+C / Ctrl+Shift+V (also Ctrl+V on Windows), or right-click | |
| Instruct an agent | [✉ Send prompt] → agent → text → [Send] | Ctrl+Shift+I |
| Answer an approval | [Allow once] / [Allow for this session] / [Deny] on the approval banner ([Details] to read more) | Alt+Y / Alt+Shift+Y / Alt+N |
| See every agent | [Control center] tab | Ctrl+Shift+O |
| Larger / smaller text | View menu | Ctrl+= / Ctrl+- |

Right-click in a pane for copy and paste, splitting and resizing, launching an agent and closing the pane, all in one menu.

![Right-click menu in a terminal pane: copy, paste, split, resize, launch agent, close pane](images/desktop/context-menu.png)

On Windows, when a pane closes, its shell exits or you quit KMttt, all of that pane's descendant processes end too, including GUI apps first launched from it (such as VS Code or a browser opened for sign-in). Open apps you want to keep using outside KMttt, or start them before you open them from a pane.

## 5. Working with AI agents

![Launch agent dialog: agent, name, account, where to start](images/desktop/launch.png)

- **Start with one click**: a pane that only has a shell shows **[▶ Claude]** and **[▶ Codex]** in its header. Click one and KMttt waits for the shell prompt, then types `claude` or `codex` for you. **New workspace** also has *Start an agent right away* (Claude Code by default; choose *None (shell only)* for an empty shell).
- **Start with options**: [Launch agent] (shortcut Ctrl+Shift+A) or the header's [Other…] lets you pick another agent, a local model, and under *Name and account* the agent name and account profile. The program must be installed (Claude Code needs the `claude` command). "In a new pane to the right" splits the screen and starts it there.
- **Launch options**: Settings > Agents adds options to the `claude` / `codex` command. *Start without approvals (risky)* adds `--dangerously-skip-permissions` (Claude Code) or `--yolo` (Codex, the same as `--dangerously-bypass-approvals-and-sandbox`). It is off by default. With it on, the agent no longer asks you before editing files or running commands, and Codex also turns off its own sandbox; KMttt hooks, the action policy and isolation profiles still apply. KMttt asks again before saving it and records it in the audit log.
- **Talk to it**: click its pane and type. From another view, use [✉ Send prompt].
  - If the agent is waiting on a question or menu, Send prompt refuses, because your text would become the answer (a menu choice). Go to its pane and answer it yourself.
- **States**: shown in the sidebar, the pane info line and the Control center.

| Shown | Meaning | What to do |
| --- | --- | --- |
| ● working | The agent is working | Wait |
| ▲ waiting for input | It is waiting for an answer, approval or choice | Use [Go to pane] on the banner and answer |
| ✓ done (unread) | It finished in the background | Check the result |
| ○ idle | Ready, already seen | Give the next instruction |
| ? unknown | The screen does not tell | Look at the pane |

Right-click a pane → "Why is the agent in this state?" shows the evidence.

**Codex in Windows PowerShell:** if you type `codex` directly in a pane, PowerShell may select npm's `codex.ps1` and block it under its execution policy (`PSSecurityException`). Run `codex.cmd` instead, or use **[Launch agent] → Codex**, which already selects the `.cmd` launcher when needed. You do not need to change PowerShell's execution policy.

### Optional Codex integration

Run `kmttt integration install codex` to connect Codex's `notify` to KMttt and install the KMttt agent skill. If another `notify` setting already exists, the command refuses to overwrite it by default.

To save and replace that setting, run `kmttt integration install codex --replace`. `config.toml` must be valid TOML for this; fix any syntax errors first. The previous notifier is disabled while the KMttt integration is installed. Features that depend on it, such as computer use in the Codex app, may stop until you remove the integration.

To keep calling the previous notifier after KMttt reporting, explicitly opt in with `kmttt integration install codex --chain` instead. KMttt reporting is attempted first with a 1-second limit, followed by a separate 3-second limit for the previous notifier. `--chain` also requires valid TOML and an existing notifier (or one saved by an earlier `--replace` install). It cannot be combined with `--replace`; to disable chaining again, run `kmttt integration install codex --replace`.

Chaining runs only the native executable whose path was resolved and registered during installation, without shell interpretation. Shells and scripts, including `.cmd`/`.bat` files, are rejected as the notifier program; Windows requires a native `.exe`. A notifier that exceeds its 3-second limit is terminated along with its descendants. A skipped or failed previous notifier is reported as `KMttt previous notify skipped or failed`.

Run `kmttt integration uninstall codex` to remove the integration and restore the saved notifier. If you have replaced KMttt's installed `notify` yourself, removal leaves your current setting and the saved notifier unchanged.

If an integration does not seem to work, run `kmttt integration status`. Each integration shows a reason code (`reason`) and a short explanation (`reason_text`): for example `config_unreadable` (the settings file cannot be read, such as a permissions problem), `config_invalid` (its contents are not valid), `notify_other_program` (Codex `notify` points at another program) or `chain_target_missing` (the program connected with `--chain` cannot be found). `ok` means it is working. The reason fields never include paths, program names or arguments.

### Local models (Ollama, LM Studio, llama.cpp)

KMttt can start Claude Code or Codex on a model server you already run on this PC. KMttt does not download or run models; it only connects.

1. Start the server yourself (for example Ollama, LM Studio's server, `llama-server` or Strata).
2. Open [Launch agent]. KMttt asks ports 11434 (Ollama), 1234 (LM Studio) and 8080 (llama.cpp and others) on 127.0.0.1 for their model lists. Found models appear under **Model** as `Local · model (server :port)`. If nothing is running the row is hidden. Other computers on the network are never searched; extra local ports can be added in Settings > Agents.
3. Pick a model and [Start]. Claude Code gets `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` and an empty `ANTHROPIC_API_KEY` for that one command only; Codex gets `-c model_provider…` overrides for that run only. Your `~/.claude` and `~/.codex` settings are not changed.
4. The pane header shows **⌂ Local · model**. When two or more panes use the same server it shows ⚠: local servers usually answer one request at a time, so replies come in turn.

Things to know: the first reply can take a minute or more because agents send long instructions first; quality and speed depend on your PC and model; Codex needs a server with the OpenAI Responses API (Ollama has it; check your server for others). A local model still edits files and runs commands, so the action policy and approvals apply the same way. `kmttt agent local` lists servers from the command line, and `kmttt agent start NAME --kind claude --local http://127.0.0.1:11434 --model MODEL` starts one.

### Account profiles per pane

Each pane can run Claude Code or Codex under its own account.

1. In the AI usage panel, click **[👤 Accounts]** → **Add profile**, enter a name (letters, digits, `-`, `_`) and choose Claude Code or Codex. KMttt creates a separate config folder for the profile and registers its hooks there.
2. In **[Launch agent]**, choose the profile under **Account**.
3. The pane header shows the account (for example `👤 work`). Click it to see whether it is signed in, and to **Sign in** or **Sign out**. For Claude Code this sends `/login` or `/logout` to the agent. Codex cannot switch accounts while running: exit Codex first, and KMttt runs `codex login` or `codex logout` at the shell prompt.

Accounts change only when you choose. KMttt never switches accounts by itself, for example to get around a usage limit. [Remove from list] keeps the profile's folder and sign-in data.

![The account dialog, opened from the account (👤 work) in a pane header](images/desktop/account.png)

## 6. Answering approval requests

When an agent in one pane tries to run a command in, type into, or read **another pane**, KMttt asks a person first. This stops an agent that was tricked by a prompt injection from tampering with your other work.

When a request arrives, the **approval banner** at the top of the window shows it right away, with the time left before it is denied and the buttons to answer. The banner keeps the same height; in a narrow window it keeps the request text visible by hiding the shortcut hints, shortening [Allow for this session] to [Session] and replacing [Details] with a click on the request text, which opens the Approvals tab. Hover a button to see its shortcut.

![Approval banner: time left, Allow once Alt+Y, Allow for this session Alt+Shift+Y, Deny Alt+N, Details](images/desktop/approval-banner.png)

[Details], or the **Approvals** tab (Ctrl+Shift+Y), shows a card per request. Below is a tool call that the action policy sent for approval, with its capabilities, matched rules and score.

![Tool call approval card in the Approvals tab: capabilities, matched rules, score](images/desktop/approval.png)

The card shows who asked (which pane in which workspace), what it wants to do (for example "Run a command in another pane", `pane.run`), the target pane, and the exact text (secrets masked). Press [Allow once] or [Deny], or answer straight from the approval banner (Alt+Y allow once, Alt+N deny). Unanswered requests are denied after the timeout (120 seconds by default, change it in Settings → Security policy); the banner and the card count down the seconds left. If KMttt is behind other windows, a Windows notification tells you, but you cannot approve from the notification: review the request in KMttt. Only a KMttt window that a person started can approve; a program started inside an agent's pane cannot.

### Allow for this session

When agents talk to each other, the same request keeps coming back. Press [Allow for this session] (Alt+Shift+Y) and **the same agent asking the same pane for the same action** is no longer asked about. The button appears only on requests that can be allowed for a session (requests between agents from an identified pane, such as sending a prompt to, reading or creating a pane). For any other request the card says why it is not offered.

![Request to send a prompt to another agent: Deny, Allow for this session, Allow once, and what the session approval covers](images/desktop/approval-session.png)

- A different direction, target or action asks again.
- Unidentified callers (`unknown`) are excluded from "Allow for this session".
- Dangerous tool calls blocked by hooks cannot be allowed this way.
- It ends automatically when a related pane closes or the program (server) quits.
- Active session approvals are listed at the top of the Approvals tab; [Revoke] or [Revoke all] undoes them any time.

![Session approvals listed at the top of the Approvals tab, with Revoke and Revoke all](images/desktop/approval-grants.png)

- If the target agent runs commands without its own approvals (for example Codex in YOLO mode), a session approval effectively hands that pane over.

## 7. AI usage: what is left and when it resets

**AI usage** at the bottom left shows how much of your Claude Code and Codex plan is left.

```
Claude Code
  5-hour limit   73% left  ████████░░
  Resets in 4h 30m
  Weekly limit   12% left  █░░░░░░░░░
  Resets in 3d 11h
  updated 4m ago
```

- **% left** = 100 − used. Bar colors: green (50% or more), yellow (20–50%), red (under 20%).
- **5-hour and weekly limits**: your plan's short and long limits. After the reset time passes it shows "Reset · updates on next use".
- The numbers are from the agent's **last response**; they do not change while you are not using it. The countdown is recalculated every time.

### Connecting Claude Code (once)

Claude Code reports usage only through the input of its **official status line** ([docs](https://code.claude.com/docs/en/statusline)), so connect it once:

1. Press [Connect] in the Claude Code box (or AI agents menu → Connect Claude usage…).
2. Read the explanation and press [Connect]. By default it also connects the **state hooks** (recommended).
3. It shows after Claude Code's next response. Claude Code's bottom line also shows `5h 23% · 7d 41%`.

Things to know:

- **Only for Claude Pro and Max subscribers.** With an API key, Claude Code does not provide usage.
- Connecting sets `statusLine` in `~/.claude/settings.json` to `kmttt statusline`; the original file is backed up as `settings.json.kmttt-backup-<time>`.
- If you already have your own status line, KMttt does not replace it unless you tick "Replace my existing status line"; yours is kept and restored on Disconnect or uninstall.
- With a custom status line, Claude Code hides its "esc to interrupt" hint, which KMttt also uses to detect "working". Connect the hooks too.
- KMttt never reads your login. It stores **only the numbers** (used % and reset time) in `%LOCALAPPDATA%\Securidge\kmttt\usage\claude.json` (Linux: `~/.local/share/kmttt/usage/claude.json`).

### Current token usage (per pane)

Press [Show current token usage] to open a panel over the terminal (the terminal keeps its size). Press it again, press Esc or click outside to close it; while it is closed nothing is read.

![Current token usage](images/desktop/tokens.png)

- Top numbers: tokens per minute over the last 5 minutes, for Claude Code and for Codex
- Line chart: the last 15 minutes; each point is the per-minute average over the 3 minutes before it
- List: each pane's last-5-minute average and its total

What is counted: **new input plus output tokens** (input re-read from cache is not counted). Values grow when a response finishes, so they move in steps every few seconds.

- **Claude Code**: counts per-response usage in each pane's conversation log. The usage display connection above is what tells KMttt which log belongs to which pane.
- **Codex**: Codex does not record which pane it runs in, so KMttt pairs each Codex pane with the latest Codex log from the same folder (marked `*`). With several Codex panes in one folder the pairing can swap.
- Remaining usage (%) is per account, so panes of the same kind share it.

When less than 15% is left the bar turns red and the approval banner tells you once ([Dismiss] hides it until the next reset).

### Codex

No integration is needed for this usage display. KMttt reads the latest usage sample from Codex's session logs (`~/.codex/sessions/**/rollout-*.jsonl`, including compressed `.jsonl.zst`; under `$CODEX_HOME` if set). It shows after you use Codex once.

`kmttt usage` prints the same data as JSON.

### Hand off work when a limit runs low

When a Claude Code or Codex usage limit drops to the handoff threshold (10% by default) and that agent is running, the alert bar shows **[Hand off]**. Change the threshold, or turn the suggestion off, with **[⇄ Handoff]** in the AI usage panel. You can also open it at any time with **[Hand off]** there.

1. Choose **From pane** (the agent that is running out) and **To pane**. Panes running another vendor's agent and panes running on a local model are listed; you can also start a new agent in the same folder, on the cloud or on a local model that is running. Cloud panes of the same vendor under another account are never offered.
2. KMttt drafts a **work summary**: folder, branch, changed files, recent tool calls, open team tasks and the last lines of the terminal. Secrets are masked. Edit it as you like.
3. Click **[Confirm and hand off]**. The summary is sent to the receiving agent as a prompt. The audit log records the handoff (which panes, how long) but not the text.

![Hand off work: from pane, to pane and the editable work summary](images/desktop/baton.png)

## 8. Control center and audit log

**Control center** (Ctrl+Shift+O) opens with two boards side by side, and below them every pane as a card (agents waiting for input first) with state, isolation level, CPU and memory, blocked calls, the last line, and [Show pane] / [Send prompt].

- **Agent work**: one line per agent with its state and, when the agent reports it, its progress, title and message (OSC 7501, see below). If you use Claude Code agent teams, each team's task list appears as a To do / In progress / Done board. The board is read-only.
- **Security**: approvals waiting for you, blocked and would-block tool calls, and alerts (file conflicts, agent configuration changes, critical events).
- The header shows the audit log status, blocks today, the Action Policy mode and the agent configuration check. Click a chip for details.

**Conflict radar.** Every 30 seconds KMttt looks at what each agent pane has changed in git (uncommitted changes and commits on its branch). When two agents change the same file, in different worktrees of one repository or in the same folder, the pane header shows **⚠ conflicts** and the Security board lists the file and panes. Merge or split the work before both finish.

**Status reported by the agent (OSC 7501).** An agent that supports the OSC 7501 program status sequence can tell KMttt directly that it is working, waiting, done or failed, with progress and a short message. KMttt prefers this over reading the screen, shows the progress in the pane header, and answers the sequence's feature query so the agent knows it is understood. A "sign-in needed" report puts a **Sign-in needed** button in the pane header that opens the account dialog.

![Control center tab: agent work and team task board, security board, and a card per pane](images/desktop/overview.png)

**Audit log** lists denied requests, suspicious instructions (prompt-injection patterns) and other security events. [Verify audit log integrity] verifies the log's hash chain and signatures.

Isolated panes cannot connect to addresses outside the allow list. Repeats from the same pane to the same address are grouped into one Info line every 10 minutes. If a tool you use (a connector, plugin and so on) needs that address, click [Allow address] on the line to add it to the allow list. A pane blocked on many different addresses in a short time gets one Caution entry. Claude Code and Codex sign-in, authentication and model addresses are always allowed, so signing in works in isolated panes (you can turn this off in Settings → Isolation).

At the top of the audit log you can filter by severity (info, warning, critical), pane, time range and text; [Export] copies the visible rows to the clipboard as CSV.

## 9. Settings

[⚙ Settings] (Ctrl+,) has seven tabs. Saving reloads the server right away; if the server rejects the new settings, the file is restored and the reason is shown. **Changes that weaken security** (Ask → Allow, Restricted isolation → No isolation, a lower log level, new allowed domains) are listed in red and confirmed again.

| Tab | What you can change |
| --- | --- |
| General | Language, theme, terminal font size, interface text size (UI scale 90-150%), default shell, screen-sharing mode, restoring some pane text after a restart |
| Agents | Options added to the `claude` / `codex` launch command, *Start without approvals (risky)*, local model server detection and extra local addresses |
| Security policy | Allow / Ask / Deny for agents sending prompts to each other, running commands in other panes, reading other panes, creating panes; approval timeout; calls per minute; extra rules |
| Isolation | Default isolation level for new panes, allowed domains and ports, memory and process limits |
| Audit log & masking | Log level (full / metadata / off), encryption, copies to another file or syslog |
| Connection & alerts | Session name, notifications, approve/deny from the web console |
| Action policy | Mode (observe / enforce / off), strictness 1–4, per-rule mode, and learning mode with per-project profiles (see below) |

[Edit settings file] opens the raw `config.toml` / `policy.toml`; saving runs the same checks as the server.

![Settings — isolation](images/desktop/settings-protection.png)

### Isolation levels

| Level | Windows | Linux | macOS |
| --- | --- | --- | --- |
| No isolation (none) | Blocks nothing | Blocks nothing | Blocks nothing |
| Restricted isolation (restricted) | **Limits memory and process count only; does not block files or network** | Blocks writes outside the project and edits to KMttt config/log; TCP only via the allow list (kernel 6.7+) | Blocks edits to KMttt config/log and outbound connections |
| Container (container) | Sees only the project folder, no KMttt socket | same | same |
| WSL (wsl) | Runs inside WSL Linux | — | — |

On Windows, use `wsl` or `container` to really contain an agent (they need WSL or Docker/Podman).

### Closing KMttt and the tray

The X button on the KMttt window asks whether to [Hide to tray] or [Quit]. This is different from [Close pane], which closes one terminal pane.

- **Hide to tray** hides the KMttt window. Agents keep running; click the KMttt icon in the notification area (tray) to bring it back.
- **Quit** stops the KMttt server too, which ends every running agent.
- Right-click the tray icon for [Open KMttt] and [Quit].
- Check [Remember my choice] or set it in Settings → General → Close button (X) to stop the question.
- Starting KMttt again while it sits in the tray brings back the existing window instead of opening a second one.

### Action policy

The Agent Action Policy Engine checks each tool call that Claude Code or Codex reports through its hooks. It normalizes bash and PowerShell commands, classifies what the call does (for example a broad deletion, an upload or reading a secret file), follows the session (for example a secret read followed by an upload) and adds up rule scores in the OWASP CRS style (critical 5, error 4, warning 3, notice 2; threshold 5).

- **Observe** (default): nothing extra is blocked. Calls that reach the threshold are marked **would block** in Recent tool calls, so you can see what enforcing would change.
- **Enforce**: those calls are blocked. **Off**: the engine is skipped.
- The built-in rules that blocked clearly dangerous calls before 1.5.0 keep blocking in every mode.
- Approval dialogs show what the engine saw: capabilities, matched rules, score and session state.
- Codex: KMttt registers its hooks in `hooks.json`. Codex runs new hooks only after you trust them once with `/hooks` in Codex.

![Settings — Action policy: mode, strictness, block threshold and project learning](images/desktop/settings-action.png)

**Learning mode.** Turn learning on for a project in the Action policy tab. KMttt collects the hosts, home-folder write paths and recurring rule hits that agents need in normal work there, and proposes items seen in at least two sessions. You choose which items to apply; each apply creates a new profile version (v1, v2, …) that you can roll back. Secret files and the self-protection rule can never become exceptions. The same commands exist on the command line: `kmttt policy profile list|learn|propose|apply|rollback`.

**Agent configuration check.** KMttt keeps hashes of Claude Code and Codex settings, skills, MCP server settings and account profile folders, and tells you when they change or contain risky settings (hooks disabled, permission prompts skipped, full access without approval, MCP packages without a pinned version). Review and accept the new state from the chip in the Control center header, or with `kmttt policy posture --accept`. The first check takes the current state as the baseline.

**Exporting decisions.** In `config.toml`, `[ledger] ocsf_file = "…"` appends decisions as OCSF Detection Findings (JSON Lines) and `webhook_url = "https://…"` sends them to a webhook. Both are off by default; only `https` is accepted, and command text is never included. Set `KMTTT_WEBHOOK_SECRET` to add an HMAC-SHA256 signature header (`X-KMttt-Signature`).

## 10. Keyboard shortcuts

| Feature | Shortcut |
| --- | --- |
| New workspace / new tab | Ctrl+Shift+N / Ctrl+Shift+T |
| Launch agent / send prompt | Ctrl+Shift+A / Ctrl+Shift+I |
| Split left/right / top/bottom | Alt+Shift+= / Alt+Shift+- |
| Enlarge pane / close pane | Ctrl+Shift+Z / Ctrl+Shift+W |
| Copy / paste | Ctrl+Shift+C / Ctrl+Shift+V (also Ctrl+V on Windows) |
| Terminal / Control center / Approvals / Audit log | Ctrl+Shift+E / O / Y / L |
| Next / previous workspace | Ctrl+Shift+PageDown / PageUp |
| Settings / Guide / Command palette | Ctrl+, / F1 / Ctrl+Shift+P |
| Go to the next waiting agent | Ctrl+Shift+J |
| Larger / smaller terminal text | Ctrl+= / Ctrl+- |

On macOS use ⌘ instead of Ctrl.

## 11. Glossary

| Term | Meaning |
| --- | --- |
| Workspace | One group for a project, holding tabs and panes |
| Pane | One terminal area of the split screen, running one program (a shell or an AI agent) |
| AI agent | An AI tool such as Claude Code or Codex that runs commands in a terminal by itself |
| Approval request | KMttt asking a person before an agent touches another pane |
| Isolation level (isolation) | How much of this computer an agent can reach |
| AI usage | How much of your plan's 5-hour and weekly limits is left |
| Audit log | A signed record of who did what and when |
| Secret masking | Replacing API keys and tokens with ●●● in pane reads and the log |
| Session | One KMttt server and all its workspaces; usually `default` |

## 12. Troubleshooting

| Problem | Cause and fix |
| --- | --- |
| "Could not connect to the KMttt server" | Press [Start server]. If that fails, check that `kmttt.exe` is in the same folder as KMttt Desktop (portable). Log: `%LOCALAPPDATA%\Securidge\kmttt\kmttt-server.log` |
| "The connection was refused by the security rules" | The app was started inside an agent's pane or by an automation tool. Start it yourself from the desktop or Start menu. This is intended. |
| SmartScreen warning | More info → Run anyway. See [Install](#1-install) to verify the file. |
| macOS "cannot be opened" warning | System Settings → Privacy & Security → Open Anyway (macOS 15 or later). See [Install](#1-install). |
| AI usage is empty | Claude: did you Connect, are you on Pro/Max, has Claude Code answered once since? Codex: use it once, then press ↻. |
| Numbers look old | They are from the last response; check "updated … ago". |
| Terminal size looks wrong | With the terminal UI (`kmttt`) open at the same time, the last client to send a size wins. Use one, or resize the window once. |
| Send prompt refused | The agent is waiting on a question or menu. Answer it in its pane. |

## 13. Uninstall

**Windows**: Start → Settings → Apps → Installed apps → **KMttt Desktop** → Uninstall. This:

1. Asks before stopping a running KMttt server (and every open terminal and agent).
2. Removes the **hooks and status line this copy registered** in Claude Code and Codex, leaving entries made by a `kmttt` installed elsewhere, and restores your own Claude status line and the Codex `notify` it saved (with `--replace` or `--chain`).
3. Removes the program files and shortcuts.
4. Asks whether to **delete settings (including security rules) and the audit log**. The default is No (keep), because the log is evidence you may need later. Kept in `%APPDATA%\Securidge\kmttt` and `%LOCALAPPDATA%\Securidge\kmttt`.

**Portable zip**: File → Stop server in the app, run `kmttt.exe uninstall --yes` (removes hooks and settings, keeps the audit log; add `--purge-ledger` to delete it too), then delete the folder.

**Linux**: run `kmttt uninstall --yes`, then `sudo apt remove k-mttt-desktop` (the package name is generated by the build tool).

**macOS**: run `/Applications/KMttt\ Desktop.app/Contents/MacOS/kmttt uninstall --yes` in Terminal, then move the app to the Trash.

> **Remove the hooks first.** With Claude Code 2.1.295 or later, the KMttt hook is registered to block tool calls when it fails. If you delete the program files without removing the hooks, Claude Code cannot use tools in any terminal. If that has already happened, delete the entries containing `kmttt hook claude` from `hooks` in `~/.claude/settings.json`.

## 14. What the app does and does not do (security)

- Every decision (approvals, rules, isolation, the log, masking) is made by the KMttt server. The desktop app is a human client with the same rights as the terminal UI.
- The app's screens load only files built into the app; it never runs scripts from the internet.
- The app does not use the methods that type into or read other panes behind your back (`pane.run`, `pane.send`, `pane.read`); it sends only keys you type.
- Links inside terminals show the full address and ask before opening, and only `http`/`https` are allowed.
- **Choosing an isolation level**: in "No isolation", an agent running as the same Windows user that deliberately attacks KMttt (for example by clicking [Allow once] through OS automation) is outside what KMttt contains; the log still records it. Run untrusted agents in `container` or `wsl`.

Details: [Security review](SECURITY-REVIEW.md).

### License and "non-commercial"

"Non-commercial personal project" means **this program is not sold or offered as a paid service**. The source code is published under MIT or Apache-2.0, and anyone may use it under those license terms. There is no warranty.
