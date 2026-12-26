/**
 * The one way a game is opened, whether it was chosen or dropped, kept from last time or bundled.
 * The order is what protects the player: the new game is read, tried and asked about while the game
 * under way still is there, which is only left once nothing is left to refuse the new one.
 */

/** A game to open, and where it comes from. */
export interface GameSource {
    name: string;
    /** Whether it came from the player's own file, which a recording of a run asks for. */
    fromFile: boolean;
    /**
     * The player chose or dropped it just now: it is tried before anything is given up for it, and
     * the file input keeps naming it.
     */
    picked: boolean;
    /** A game that needs firmware asks for it before the game under way is left. */
    asksFirmwareFirst: boolean;
    read(): Promise<Uint8Array>;
    /** Says that `read` failed. */
    unreadable(error: unknown): void;
}

/** What `openGame` hands to `start`: the game it read. */
export interface OpenedGame {
    name: string;
    bytes: Uint8Array;
    fromFile: boolean;
}

/** The page's side of opening a game. */
export interface OpenGameSteps {
    /** Errors are about `name` from now on; returns how to go back to the name before. */
    nameForErrors(name: string): () => void;
    /** Keeps a picture of the game under way, for its card. */
    takePicture(): void;
    /** Whether the game under way is kept because these bytes will not load, having said so. */
    refusesToLoad(bytes: Uint8Array, name: string): Promise<boolean>;
    /** The firmware asked for now, `undefined` when none is, `null` when the pick is dropped. */
    firmwareBeforeLeaving(bytes: Uint8Array, name: string): Promise<Uint8Array | null | undefined>;
    /** Whether the game under way may be left for `name`, asking the player where it must. */
    mayLeave(name: string): Promise<boolean>;
    grabPointer(): void;
    /** Whether any console plays `name`. */
    isGame(name: string): Promise<boolean>;
    refuse(name: string): void;
    /** Leaves the game under way, and the library over it. */
    leave(source: GameSource): void;
    /** Starts the game; `false` means it did not start and the focus stays where it is. */
    start(game: OpenedGame, firmware: Uint8Array | undefined): Promise<boolean>;
    focus(): void;
}

export async function openGame(source: GameSource, steps: OpenGameSteps): Promise<void> {
    const { name } = source;
    // Named at once, so an error names the game that failed, not the one under way.
    const nameBack = steps.nameForErrors(name);
    let bytes: Uint8Array;
    try {
        bytes = await source.read();
    } catch (error: unknown) {
        source.unreadable(error);
        return;
    }
    // Taken now: trying the game builds a console of its own, which can grow the memory the last
    // frame is read from and leave nothing to take (nr-42hg).
    steps.takePicture();
    if (source.picked && (await steps.refusesToLoad(bytes, name))) return;
    const firmware = source.asksFirmwareFirst ? await steps.firmwareBeforeLeaving(bytes, name) : undefined;
    if (firmware === null || !(await steps.mayLeave(name))) {
        nameBack();
        return;
    }
    steps.grabPointer();
    if (!(await steps.isGame(name))) {
        steps.refuse(name);
        return;
    }
    steps.leave(source);
    if ((await steps.start({ name, bytes, fromFile: source.fromFile }, firmware)) !== false) steps.focus();
}
