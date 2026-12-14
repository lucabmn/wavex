/** What an integrations backend does for Wavex: connects a person's
 * accounts in other services and runs tools there as that person. The
 * routes speak only this, so the backend behind it can be replaced. */

/** The services a person can connect, by the id Wavex names them with. */
export const APPS = [
  { id: "sharepoint", name: "SharePoint" },
  { id: "onedrive", name: "OneDrive" },
  { id: "outlook", name: "Outlook" },
  { id: "teams", name: "Microsoft Teams" }
] as const;

export type AppId = (typeof APPS)[number]["id"];

export const appOf = (id: unknown): AppId | undefined => APPS.find((a) => a.id === id)?.id;

export const appName = (id: AppId): string => APPS.find((a) => a.id === id)!.name;

/** `pending` until the person finishes signing in; `broken` when the
 * service no longer honours it and they have to connect again. */
export type ConnectionState = "connected" | "pending" | "broken";

export interface Connection {
  readonly id: string;
  readonly app: AppId;
  readonly state: ConnectionState;
  /** Epoch milliseconds, 0 when the backend doesn't say. */
  readonly createdAt: number;
}

export interface Tool {
  readonly name: string;
  readonly title: string;
  readonly description: string;
  /** JSON Schema of the arguments. */
  readonly input: Record<string, unknown>;
  /** Whether it changes anything. A tool the backend doesn't mark as
   * read-only counts as one that does. */
  readonly writes: boolean;
}

export interface CallResult {
  readonly ok: boolean;
  readonly data?: unknown;
  readonly error?: string;
}

/** The backend failed or refused. `message` is fit to show; it never
 * carries a key. */
export class ProviderError extends Error {
  constructor(
    readonly status: number,
    message: string
  ) {
    super(message);
  }
}

export interface IntegrationProvider {
  /** The person's connections, newest first. `user` is the name the
   * backend knows them by (`providerUser`), never their Wavex id. */
  connections(user: string): Promise<Connection[]>;
  /** A page where the person signs in to `app`; it ends at `callbackUrl`. */
  connect(user: string, app: AppId, callbackUrl: string): Promise<{ url: string; expiresAt?: number }>;
  /** Removes a connection and revokes what it held. */
  disconnect(id: string): Promise<void>;
  tools(app: AppId): Promise<Tool[]>;
  call(user: string, connection: string, tool: string, args: Record<string, unknown>): Promise<CallResult>;
}
