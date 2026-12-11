/**
 * A copy of a frame the core handed out as a view into wasm memory. The view detaches (length 0)
 * if a later wasm call grows linear memory, and the game host makes such a call (the state hash)
 * between running a shared frame and handing its picture back (nr-h83v, nr-99pa.9.5).
 */
export function ownedFrame(view: Uint8Array): Uint8Array {
    return view.slice();
}
