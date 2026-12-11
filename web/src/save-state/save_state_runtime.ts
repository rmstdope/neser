/** The running game's whole state, asked of the game host and answered later (nr-99pa.9.2). */
export interface SaveStateRuntime {
    save_state_bytes(): Promise<Uint8Array>;
    load_state_bytes(bytes: Uint8Array): Promise<unknown>;
}
