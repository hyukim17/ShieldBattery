/** The parts of a `BrowserWindow` the taskbar flash uses. */
export interface FlashableWindow {
  isDestroyed(): boolean
  flashFrame(flag: boolean): void
}

/**
 * Flashes the app window's taskbar entry to get the user's attention, until they've seen it.
 *
 * Windows keeps an entry flashing until its window comes to the front, and a game's window coming
 * to the front doesn't count. So the running games are asked to report the user's next click or
 * key press in their windows, and the owner stops the flash on that report as well as when the app
 * window comes to the front. A game window coming to the front by itself isn't taken as seeing the
 * flash: the game brings its window forward when it starts, whether or not the user is there.
 */
export class TaskbarFlash {
  private flashing = false

  /**
   * `reportNextGameInput` asks the game `gameId`, or with none every running game, to report the
   * user's next click or key press in its window.
   */
  constructor(
    private getWindow: () => FlashableWindow | null,
    private reportNextGameInput: (gameId?: string) => void,
  ) {}

  start() {
    const window = this.getWindow()
    if (!window || window.isDestroyed()) {
      return
    }
    window.flashFrame(true)
    this.flashing = true
    this.reportNextGameInput()
  }

  /** Asks a game whose window shows while the flash is on, which wasn't asked yet, to report. */
  gameWindowShown(gameId: string) {
    if (this.flashing) {
      this.reportNextGameInput(gameId)
    }
  }

  stop() {
    this.flashing = false
    const window = this.getWindow()
    if (window && !window.isDestroyed()) {
      window.flashFrame(false)
    }
  }
}
