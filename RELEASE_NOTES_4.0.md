# Wavex 4.0

## 4.6.1

**The newest models.** The model list leaves out models a newer one has replaced. **Show older models** at the foot of the list brings them back, for each agent, and a search still finds them. One you starred or have chosen stays. Claude's newest model now shows its own name and options. After Claude Code or Codex updates, its models are listed again at once, and a new chat you chose no model for uses the newest default.

**Voice with Codex 0.178 or later.** Voice calls on a computer start again. Codex changed how its audio helper takes a call, and Wavex now follows.

## 4.6.0

Each of these needs 4.6.0 or later on the computer the chat or project runs on. Where a computer has an older one, Wavex doesn't offer the feature there.

**A calmer interface.** Settings, dialogs, pull requests and routines say less and line up better. Most explanations now sit in a tooltip on the setting they belong to, and settings search still finds them.

**CLIProxyAPI hubs.** A hub you already run can now also run Claude Code and Codex chats, with the models it offers. Connect it in **Settings → Providers → CLIProxyAPI hubs**. A hub may run on another of your computers: Wavex goes there for it. Set a hub up on your other computers in one click, or take the one another computer has. Wavex starts no hub and never shows its keys.

**At a limit.** In **Settings → Providers → At a limit**, choose for each agent what a chat does when an account reaches its plan limit: ask you, use the next account, or wait for the reset. Drag accounts, hub accounts included, into the order you want. When a chat asks, a card over the composer offers the next account or waiting. A chat that switches by itself says so in its transcript.

**Needs you.** Answer a chat's question, allow or deny a request, or approve a plan right from **Needs you**, without opening the chat. Chats without an agent that wait on you are listed there too. If the chat's computer is offline, your answer arrives when it's back.

**Pull requests.** A chat with a pull request can look after it. It wakes when checks fail, a review asks for changes or a conflict appears, and you choose for each whether it reacts, only takes note, or ignores it. After five wakes without a word from you, it pauses until you write. An agent (Codex or Claude) can review a pull request or a chat's own changes. You sort its findings and send the ones you want to the chat. Wavex posts nothing to GitHub on its own. A pull request now reads in chapters: its changes grouped by folder and commit, with tests and generated files folded at the end. An agent can also write a guide that explains the change before its chapters.

**Writing while an agent works.** Enter now steers: your message reaches the agent at its next step. Alt+Enter queues it for after the turn. Turn off **Enter steers** in **Settings → Shortcuts** to swap the two. The keys for queue, steer and interrupt can be changed there too.

**Move a chat.** Choose **Move to…** in a chat's menu to continue it on another of your computers. It keeps its history and works in its own copy of the project there, with your commits and changed files on its branch. Your draft goes along. If something stands in the way, such as an unfinished merge, the dialog says what to do first.

**Goals.** Give a chat a goal from the **+** menu, the command palette or `/goal`. The chat keeps working on its own until the goal is reached, it gets stuck, or its turns run out (10 unless you set more). Optionally, a command decides when it's done, and time, cost and helpers can be limited too. A line over the composer shows how far it got. From there you pause it, resume it, give it five more turns or end it.

**Compare models.** In a new chat's model picker, choose **Try on several models…** and pick 2 to 4. Each works on the same prompt in its own copy of the project, from the same commit. The comparison page shows their changes, time, cost and summary side by side. Ask a reviewer for a verdict; it reads the changes without knowing which model made them. **Continue with this one** keeps or archives the other chats. Nothing is deleted.

**Routines from GitHub.** A routine can start when something happens in a repository: a pull request opened, ready or merged, a review requested, an issue opened or labeled, a comment, failing checks or a release. It checks every few minutes, at least five apart, using GitHub CLI on that computer. By default only people with write access can start it, at most 20 runs a day. Text from GitHub reaches the agent as a quote, never as an instruction. Each routine shows its recent runs, including skipped ones and why.

**Worktree environment.** In a project's panel, **Worktree environment** sets what each new worktree gets before its agent starts. Copy files git ignores, such as `.env`, and start commands like a dev server. The agent can wait until they're ready. The files stay on that computer and are never shown, sent or synced.

**Edit a sent message.** Edit your own message where it stands, with the pencil, its menu or Shift+↑, and the chat goes back to that point. You choose whether files go back too. Only files nothing else has changed since go back. The chat as it was before is kept as an archived chat, and **Undo** works until you send the next message. It only touches files the edit itself put back and nobody has changed since, and names those it leaves. Commits and pushes are not taken back.

## 4.2.0

Start and use a **Box on any of your own computers** from whichever one you sit at. Choose **Box on** that computer under **Work in**; Wavex takes the same repository there if it has it. The Box runs there with that computer's logins and settings, and the chat, terminals, previews and `localhost` work from here. **Settings → Boxes** shows each computer's Boxes. If the computer is off, the chat says so and never runs elsewhere instead.

Writing to a stopped Box from another computer now starts it. In 4.1.0 only the computer that made the Box could.

Both computers need 4.2.0 or later. An older one isn't offered for new Boxes, or asks for an update.

## 4.1.0

Run a chat in a **Box**, an isolated Linux machine for that one chat. Pick a project with Git, start a new chat and choose **Box on this computer** under **Work in**. Your project, its branch with uncommitted changes, `.env` files, Git sign-in, agent logins and personal skills come along. Terminals, changes, project actions, Docker and previews work as they do on your computer. Chats without a Box work as before.

The first Box takes about five minutes to prepare; later ones start in seconds. A Box stops when idle and starts again when you write. Push from it, or choose **Copy to this computer** to get its branch into your local repository. Deleting the chat deletes its Box, with any work you neither pushed nor copied.

Boxes can also run at [cubicle.sh](https://cubicle.sh). Add your own token in **Settings → Boxes**. Cubicle bills you for them, and your logins go there only after you turn that on.

In the built-in browser, `localhost` beside a chat now means the device the chat runs on, be it a Box or another of your own devices. Each Box has its own browser sign-ins. Your other devices need 4.1.0 or later for this.

Boxes on this computer were tested on Windows. macOS, Linux and Cubicle are new in this release and less tested.

## 4.0.2

Your personal agent skills now stay the same on all your own devices. Skills from your home folders, such as `~/.claude/skills`, `~/.agents/skills` and `~/.codex/skills`, sync automatically once every device runs 4.0.2 or later and is signed in to the same account. Wavex stores them in your account on its server.

Changes and deletions reach every device, and the newest change wins. Replaced and deleted versions can be restored for 30 days. Open **Settings → Devices → Skills** to see each skill, keep one on this device only, restore a version or turn syncing off for this computer.

Skills that come with plugins or live in a project are not synced, nor are `.env` files and skills over 16 MB or 2,000 files. Team devices, Cloud machines and sandboxes take no part.

## 4.0.1

Right-click a project in Chats and choose **Share with another device…**. **Copy & link** transfers the current Git branch and its history, including unpushed commits. Both computers need 4.0.1 or later and Git. Review the destination and commit before sending. The copy excludes local edits, submodule contents and Git LFS objects. The Git bundle limit is 512 MiB.

**Agents → Devices** shows local MicroVM availability. This build has no local MicroVM provider. You can run agents on a connected computer.

## Agents v2

Open **Agents → Overview** to send a goal to the team lead. Follow work by status, open a delegated conversation and handle requests in **Needs you**. A new task can include instructions so work starts immediately. The office remains available in the overview menu.

Use **Pin to Chats** to keep up to three agents above your projects. The first open request is shown there too. Hide the shortcuts from their menu and bring them back from Overview.

**Run in parallel** creates a task for each selected agent. Edit the shared goal, add separate instructions and start the tasks together. Retry a failed creation independently. A failed send leaves an editable draft in its task. Clicking another control no longer sends the goal.

Open **Apps & plugins** to connect apps, configure MCP servers, browse plugins or start one of five workflows. Review changes, check releases, triage mail or issues, or check a deployment. Each workflow opens an editable task or schedule. **Manage** shows the selected agent’s app and MCP access, available skills and plugin tools. New MCP presets cover Neon, Prisma, Netlify and Render.

The floating desktop sidebar shows requests and progress alongside other apps. Pin it to the primary display from its header or Settings. Resize it, collapse it to icons or turn it off. Re-enable it with **Show the agent dock** in Settings. Desktop platforms without dock support keep the in-app overview.

A missing or invalid update no longer clears the last complete agent list. Wavex keeps acknowledged workspace changes visible until the server copy arrives, even across a restart. Assigned tasks are reachable from the coordinator and the assignee.

## Chats and usage

- Open a subagent row to see its latest update and nested work. Follow up in linked chats or retry a failed task where supported. Provider-only subagents without a linked chat are read-only.
- Recognized development servers running through Wavex appear next to the project. Open one from its port badge, or choose another server from the project menu.
- Automatic delegation notices combine identical completed replies and limit successful previews to 4,000 characters each within a shared 12,000-character budget. Full replies remain in the original chats.
- A quote shows its source and a preview. Hover to check the passage before sending.
- The mention picker shows keyboard controls and explains empty searches. Page Up and Page Down move through results. A keyboard selection follows the same item when more results arrive.
- Rapid chat changes reuse the wallpaper while the transition settles.
- On Windows, voice startup finds the media helper alongside the installed Codex package even when the launcher is a hard link.
- Usage displays recorded turns while older history loads. Figures are provisional until that import finishes. Unchanged charts keep their state when the report refreshes.

## Connected computers

Pair a trusted Linux or Windows x64 server from **Settings → Devices**, then choose the computer when installing or signing into a supported provider. Each computer has its own credentials. Providers that only support API keys still need local configuration.

Use **Settings → Projects → Git & devices** to clone a project or link an existing checkout, sign in with GitHub CLI, and fetch, fast-forward or push from the desktop. Each computer keeps its own working tree. Only Git commits travel through the remote.

Update both computers before using remote actions. The one-command installation needs the matching installer and command-line release. The Windows server runs while its terminal stays open. See the [setup instructions](README.md#pair-a-personal-server).
