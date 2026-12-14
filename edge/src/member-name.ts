import type { Env } from "./env";
import { memberNameOf } from "./team";
import { userDirectoryStub } from "./user-directory";

const NAME_TTL_MS = 60_000;
const MAX_NAMES = 10_000;
const names = new Map<string, { readonly until: number; readonly name: string | undefined }>();

/** What a team's member is called: the name they signed in with, as the
 * edge's own directory of who signed in keeps it (user-directory.ts). A
 * token names its holder by id alone, so the directory is asked, and the
 * answer kept a minute: a member's pushes ask it once, not each time.
 * Nothing where they gave no name or the directory couldn't be asked, and
 * never an email address in a name's place. */
export const memberName = async (env: Pick<Env, "USER_DIRECTORY">, userId: string, now = Date.now()): Promise<string | undefined> => {
  const kept = names.get(userId);
  if (kept !== undefined && kept.until > now) return kept.name;
  const directory = userDirectoryStub(env);
  if (!directory) return undefined;
  let name: string | undefined;
  try {
    const profile = (await directory.profiles([userId]))[userId];
    name = memberNameOf([profile?.firstName, profile?.lastName].filter(Boolean).join(" "));
  } catch (e) {
    console.warn("team: couldn't ask what a member is called", e instanceof Error ? e.name : "error");
    return undefined;
  }
  if (names.size >= MAX_NAMES) names.clear();
  names.set(userId, { until: now + NAME_TTL_MS, name });
  return name;
};

/** Has the next request ask again. */
export const forgetMemberName = (userId: string): void => {
  names.delete(userId);
};
