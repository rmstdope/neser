/**
 * A copy of a frame the core handed out as a view into wasm memory. The view detaches (length 0)
 * if a later wasm call grows linear memory, and netplay makes such calls (state hash, save and
 * load state, the lockstep packet) between running the frame and drawing it (nr-h83v).
 */
export function ownedFrame(view: Uint8Array): Uint8Array {
    return view.slice();
}
