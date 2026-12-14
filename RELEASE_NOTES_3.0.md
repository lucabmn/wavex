# Wavex 3.0

## Work with agents

- Give each agent its own instructions, model, working folder and memory. Keep ongoing work in its main chat and open separate chats for individual tasks.
- Choose a **Chief** to delegate tasks and propose new agents for your approval. Schedule recurring work with routines, follow tasks on the **Board** and review questions and requests in **Needs you**. On desktop, both **Agents** in the sidebar and **Needs you** count pending requests. Agent cards count chats only.
- Call an agent with **Voice** after signing in to Codex with ChatGPT. On Windows and macOS, turn on the optional agent dock to see which agents need your attention.
- On iPhone, approving or declining a request from a notification requires device authentication and confirmation in Wavex. Android does not support push notifications in this version. Open Wavex on Android to check requests.

## Choose where agents work

- **Your computer.** Choose which connected apps a private agent may read. It asks for approval before making changes through those connections.
- **Private Cloud.** With Cloud enabled, a supported model and a compatible home computer, you can start a dedicated machine for each private agent without a repository. Creating the agent starts the machine. It uses Cloud credits while awake. Files can expire while it sleeps, so save important work elsewhere. Once files expire, only **Start fresh** can replace the machine. It cannot recover your files. Scheduled routines cannot wake the machine. Connected apps are unavailable. Private Cloud agents stay isolated from your computers.
- **Cloud project chats.** A project chat in the Cloud can access your computers only after you explicitly allow it for that chat. Confirm access again for older chats. Account defaults no longer grant access.
- **Team device.** Share agents with view, use or manage permissions. Each member can grant read-only access to their own connected accounts in their chats with the agent. Team devices run without a sandbox and support only Codex and Muse. Use a team device only if everyone on the team trusts each other. An agent can read other members' local files and the team device's keys. Local sandboxes and Cloud hosting for team agents are unavailable in 3.0.

## Account changes

To finish signing in, create or switch organizations, or sign out, use the device where you want the change to take effect. You can no longer do this remotely.

## Upgrading

If you manage a Wavex deployment, update Edge before updating clients. Refresh older runner tokens for servers and team devices if they lack an enrollment timestamp. With WorkOS authentication, the updated Edge rejects those tokens. If the device record itself lacks the timestamp, re-enroll the device.
