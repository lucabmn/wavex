# Wavex

Control your coding agents (Claude Code, Codex, Cursor, OpenCode, Devin, Grok, Hermes, Pi, Antigravity, Muse Code, fx) locally by default, with optional multi-device sync.

*English | [简体中文](README.zh-CN.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | [Español](README.es.md)*

## Desktop app

Download the latest release for your platform from [GitHub Releases](https://github.com/lucabmn/wavex/releases/latest):

- **macOS** (Apple silicon, macOS 13+) — `wavex-<version>-macos-arm64.dmg`
- **Windows** — `wavex-<version>-windows-x86_64-setup.exe`
- **Linux** — `wavex-<version>-linux-<arch>.tar.gz`, then run its `install.sh`

No account or network connection is needed; sessions stay on your device. The desktop app is built on [zgx](https://zgx.zeron.sh) (native Rust with a hot-reloading Luau UI supporting plugins, templates, and themes) and updates itself.

## Headless (CLI)

For servers and other machines without a display, such as a VPS that keeps agents running after you close your laptop. To install on Linux, run

```bash
curl -fsSL https://wavex.codes/install.sh | sh
wavex status
```

On a fresh installation with a systemd user session, the installer enables a background service. Otherwise follow the instructions it prints.

```bash
wavex status      # local/synced mode and engine status
wavex update      # update to the latest release
wavex daemon start|stop|restart|status
```

## Pair a personal server

On the signed-in desktop, open **Settings → Devices → Pair a computer → Get a code**. On a computer you trust, run the matching command as the user who will run Wavex. Use a dedicated machine or Windows account for a headless server. A normal desktop signed in to your account is already a connected computer.

### Linux

```sh
curl -fsS https://wavex.codes/install.sh | sh -s -- --pair
```

With no systemd user session, keep the terminal open for the foreground engine. Existing custom services are preserved. Start them yourself if needed.

### Windows x64

Run this in PowerShell with a stable 4.0.0 or newer release available on the Wavex release feed.

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://wavex.codes/pair.ps1)))
```

The installer verifies the release ZIP against the manifest and extracts the console engine to `%LOCALAPPDATA%\Wavex\server\<version>`. Keep the terminal open. To start the engine again, use the `headless` command the installer prints. No startup task or service is added.

### Finish setup

Enter the one-time code at the terminal prompt within ten minutes. Keep it private. The server creates its own device key and gains access to your workspace. Your account can run commands on the server.

Already installed? Stop the engine, run `wavex pair`, then start the engine again. Use **Agents → Devices** to revoke a server or remove an unused pairing. A team device has a separate enrollment flow.

Once the server is online, choose **Providers** next to it in **Settings → Devices**. Check the target name, install a supported provider, then sign in. For Codex, enter the device code on the [official verification page](https://auth.openai.com/codex/device) only for a login you started. You may need to enable [device code access](https://developers.openai.com/codex/auth). Other providers use their existing browser or code flows. Credentials stay on the selected computer. For key-only providers, configure the key directly there. Changing devices cancels a pending login. An installation already running can finish on the original device.

## Use one project on several computers

With Wavex 4.0.1 or later and Git on both computers, right-click a project in the sidebar and choose **Share with another device…**. Select **Copy & link** on an online destination. Review the branch, commit and new folder before confirming. The default destination is a new folder under the destination user's home directory.

Copy sends the current local branch and its committed history through Wavex, including commits you have not pushed. Check the history for sensitive data before sharing. The Git bundle must fit within 512 MiB. Local edits, submodule contents and Git LFS objects stay behind. This works without a Git host or GitHub login. The result is a separate checkout, with no automatic file mirroring.

For an existing checkout or a hosted repository, choose **More Git options** or open **Settings → Projects → Git & devices**.

1. Make sure Git is installed on the destination. For a private GitHub repository, install GitHub CLI (`gh`) there, choose **Sign in with GitHub** and authorize the displayed code from the desktop. This configures HTTPS access for the destination user. SSH and other hosts use credentials configured on that computer.
2. Enter an existing parent directory on the destination (or `~` for the home directory) and choose **Clone & link**. This checks out the default branch. For an existing copy, enter its repository root and choose **Attach existing**. Wavex checks the repository identity before linking it. Repeat for each device.
3. Commit changes on the working computer and choose **Push**. On each other computer choose **Fetch**, review the branch and counts, then **Fast-forward**. Use the same branch tracking the same name on origin. Resolve divergent histories and unfinished Git operations in your checkout.

Each computer keeps its own files. Uncommitted edits, ignored files and local credentials stay on that computer.

## Run a chat in a Box

A Box is an isolated Linux machine for one chat. The agent gets your project there and can't reach the rest of your files.

1. Pick a project with Git and start a new chat.
2. Under **Work in**, choose **Box on this computer** and send your message. The first Box takes about five minutes; later ones start in seconds. **Settings → Boxes → Prepare** does that work ahead of time.
3. Work as usual. Terminals, changes, Git and previews belong to the Box, and a web server you start there opens in your preview panel. In the built-in browser, `localhost:3000` beside a Box chat is the Box's port 3000. Each Box has its own browser sign-ins, which are deleted with it.
4. Push from the Box, or choose **Copy to this computer** in the chat's menu to get its branch into your local repository. Your open files stay as they are.

Your branch comes along with unpushed commits, uncommitted changes, `.env` files, your Git sign-in, agent logins and personal skills. Ignored folders such as `node_modules` and your SSH keys stay behind, so install dependencies in the Box. The agent in a Box can read what came along, and it has internet access.

A Box stops when idle and starts again when you write. Deleting the chat deletes its Box, with any work you neither pushed nor copied.

**On another of your computers:** under **Work in** you also find **Box on** each of your other computers that is online, for the projects there. The Box runs on that computer with its logins and settings, and you use the chat from here: terminals, previews and `localhost` included. Writing from any of your computers starts a stopped Box. The computer has to be on, and each one needs Wavex 4.2.0 or later.

**Cubicle:** to run Boxes at [cubicle.sh](https://cubicle.sh) instead, add your own token in **Settings → Boxes**. Cubicle bills you for them. Logins, your Git sign-in and env files go there only after you turn that on.

## More in a chat

- **CLIProxyAPI hubs** you already run can show your plan limits and run Claude Code and Codex chats, also from a hub on another of your computers: **Settings → Providers → CLIProxyAPI hubs**.
- **At a limit**, a chat asks, uses your next account or waits for the reset, in the account order you set under **Settings → Providers → At a limit**.
- **Move to…** in a chat's menu continues the chat on another of your computers, in its own copy of the project there.
- **Goals** (`/goal`) keep a chat working on its own until the goal is reached, within the turns you give it.
- **Try on several models…** in a new chat's model picker runs one prompt on 2 to 4 models, each in its own copy of the project, and compares them side by side.
- **Pull requests:** a chat can look after its pull request and react to checks, reviews and conflicts. An agent can review a pull request or a chat's changes, and a pull request reads in chapters, with an agent's guide if you ask for one. Wavex posts nothing to GitHub on its own.
- **While an agent works**, Enter steers it at its next step and Alt+Enter queues your message for after the turn. **Settings → Shortcuts → Enter steers** swaps them.
- **Routines** can start when something happens in a GitHub repository, not only on a schedule.
- **Worktree environment** in a project's panel copies ignored files such as `.env` into each new worktree and starts what it needs before the agent does.
- **Needs you** lets you answer questions, requests and plans without opening the chat.
- **Edit a sent message** in place to take the chat back to that point. The chat as it was is kept, archived.

See [RELEASE_NOTES_4.0.md](RELEASE_NOTES_4.0.md) for details.

## Multi-device sync (optional)

Sign in to start an agent on one device and follow or drive it from another:

```bash
wavex daemon stop
wavex login        # or: wavex logout to return to local-only
wavex daemon start
```

Devices signed in to the same account can read and write each other's workspace files, so only sign in devices you trust. Existing local sessions are never uploaded.

### Personal skills

From Wavex 4.0.2, skills in your home folders (`~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills` and those of other supported agents) sync between your own signed-in devices. Syncing is on by default and stores the skills in your account on the Wavex server. Wavex leaves out `.env` files, but not other secrets, so keep keys out of skill folders.

Open **Settings → Devices → Skills** to turn syncing off for a computer, keep a skill on one device, or restore a replaced or deleted version within 30 days. Skills from plugins and projects are not synced. Team devices, Cloud machines and sandboxes take no part.

---

Developing or curious how it works? [Ask DeepWiki](https://deepwiki.com/lucabmn/wavex), read [ARCHITECTURE.md](ARCHITECTURE.md), or see [CONTRIBUTORS.md](CONTRIBUTORS.md) and [apps/zgx/README.md](apps/zgx/README.md).

Licensed under the [MIT License](LICENSE).
