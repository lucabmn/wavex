# Wavex 4.0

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
