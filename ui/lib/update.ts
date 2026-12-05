/** Where the latest published release is read from. Nothing about this machine is sent with the request. */
export const RELEASES_API = 'https://api.github.com/repos/mintsoft-opensource/agent-dash/releases/latest';

/** "v1.2.3", "1.2" or "1.2.3-beta.1" as numbers; null when it does not start with a version. */
export function parseVersion(text: string): number[] | null {
  const match = /^v?(\d+)(?:\.(\d+))?(?:\.(\d+))?/.exec(text.trim());
  return match ? [Number(match[1]), Number(match[2] ?? 0), Number(match[3] ?? 0)] : null;
}

/** Negative when `a` is older than `b`, positive when newer, 0 when equal or not comparable. */
export function compareVersions(a: string, b: string): number {
  const left = parseVersion(a);
  const right = parseVersion(b);
  if (!left || !right) return 0;
  for (let index = 0; index < 3; index++) if (left[index] !== right[index]) return left[index] - right[index];
  return 0;
}

export type UpdateState = 'current' | 'available' | 'none' | 'error';

export interface UpdateCheck {
  state: UpdateState;
  latest: string | null;
  message: string;
}

/** What a response of the releases API means for the running version. */
export function readRelease(current: string, status: number, body: unknown): UpdateCheck {
  if (status === 404) return { state: 'none', latest: null, message: 'No release has been published yet.' };
  if (status === 403 || status === 429) return { state: 'error', latest: null, message: 'GitHub is limiting requests from this network. Try again later.' };
  const tag = body && typeof body === 'object' ? (body as { tag_name?: unknown }).tag_name : null;
  if (status !== 200 || typeof tag !== 'string' || !parseVersion(tag)) return { state: 'error', latest: null, message: `GitHub answered ${status} without a release version.` };
  return compareVersions(tag, current) > 0
    ? { state: 'available', latest: tag, message: `${tag} is available. You have v${current}. Nothing is installed automatically.` }
    : { state: 'current', latest: tag, message: `v${current} is the latest release.` };
}

/** Asks GitHub for the latest release. Read-only: it only reports, it never downloads or installs. */
export async function checkForUpdate(current: string, fetcher: typeof fetch = fetch): Promise<UpdateCheck> {
  try {
    const response = await fetcher(RELEASES_API, { headers: { Accept: 'application/vnd.github+json' }, cache: 'no-store', credentials: 'omit', referrerPolicy: 'no-referrer' });
    return readRelease(current, response.status, await response.json().catch(() => null));
  } catch {
    return { state: 'error', latest: null, message: 'Could not reach GitHub. Check the network connection.' };
  }
}
