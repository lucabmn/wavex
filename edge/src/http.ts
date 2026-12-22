export const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json" }
  });

export const jsonError = (status: number, error: string, message: string): Response =>
  json({ error, message }, status);

export const readJsonBody = async (request: Request, maxBytes: number): Promise<unknown> => {
  const declared = Number(request.headers.get("content-length") ?? "0");
  if (declared > maxBytes) return undefined;
  let text: string;
  try {
    text = await request.text();
  } catch {
    return undefined;
  }
  if (text.length > maxBytes) return undefined;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
};

export const unavailable = (): Response => {
  const response = json({ error: "unavailable" }, 503);
  response.headers.set("Retry-After", "30");
  return response;
};

// workerd marks exceptions crossing the RPC boundary. Some quota/reset
// failures arrive as plain errors before the object can be dispatched.
export function isObjectUnavailable(error: unknown): boolean {
  if (!(error instanceof Error)) return false;
  // `remote` alone also marks a bug thrown inside the object: that one stays a 500.
  const remote = error as Error & { overloaded?: boolean; retryable?: boolean; remote?: boolean };
  return remote.overloaded === true || remote.retryable === true ||
    (remote.remote === true && /disconnect|reset|overload|network/i.test(error.message)) ||
    /durable object.*(?:overload|exceed|limit|reset|unavailable|disconnect)|(?:exceed|limit|reset).*durable object|too many requests for the same object/i.test(error.message);
}
