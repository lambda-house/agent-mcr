import { harnessApi, type Hosted } from './harness';

/**
 * The session that runs this conversation now, from a list read for the question: a page's own can be out of
 * date (MCR-865). Asked before a resume, and again when the service refused one, so a conversation that runs is
 * opened and not refused. By id alone, as the service's own check for a second copy. A list that cannot be read
 * names none: the resume goes on, or keeps the reason it was refused for.
 */
export async function runningSession(conversation: string): Promise<Hosted | undefined> {
  try { return (await harnessApi.list()).find(h => !h.exit && h.harness?.agentSession === conversation); }
  catch { return undefined; }
}
