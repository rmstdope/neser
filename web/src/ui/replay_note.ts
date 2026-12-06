/**
 * The note a replay ends with (nr-qs43): plain when every checkpoint matched the recording, and
 * naming how many did not otherwise, as the desktop's playback reports its mismatches.
 */
export function replayFinishedNote(mismatches: number, verified: number): string {
    if (mismatches === 0) return "Replay finished.";
    const noun = verified === 1 ? "checkpoint" : "checkpoints";
    return `Replay finished: ${mismatches} of ${verified} ${noun} did not match.`;
}
