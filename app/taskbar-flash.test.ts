import { describe, expect, test } from 'vitest'
import { FlashableWindow, TaskbarFlash } from './taskbar-flash'

class FakeWindow implements FlashableWindow {
  destroyed = false
  flashes: boolean[] = []

  isDestroyed() {
    return this.destroyed
  }
  flashFrame(flag: boolean) {
    this.flashes.push(flag)
  }
}

function setup() {
  const window = new FakeWindow()
  const reports: Array<string | undefined> = []
  const flash = new TaskbarFlash(() => window, gameId => reports.push(gameId))
  return { window, reports, flash }
}

describe('app/taskbar-flash', () => {
  test('flashes and asks every running game to report the next input', () => {
    const { window, reports, flash } = setup()
    flash.start()
    expect(window.flashes).toEqual([true])
    expect(reports).toEqual([undefined])
  })

  test('asks a game whose window shows during the flash to report the next input', () => {
    const { reports, flash } = setup()
    flash.start()
    flash.gameWindowShown('a')
    expect(reports).toEqual([undefined, 'a'])
  })

  test('leaves a game whose window shows without a flash alone', () => {
    const { reports, flash } = setup()
    flash.gameWindowShown('a')
    flash.start()
    flash.stop()
    flash.gameWindowShown('b')
    expect(reports).toEqual([undefined])
  })

  test('stops the flash', () => {
    const { window, flash } = setup()
    flash.start()
    flash.stop()
    expect(window.flashes).toEqual([true, false])
  })

  test('does nothing without a window', () => {
    const reports: Array<string | undefined> = []
    const flash = new TaskbarFlash(() => null, gameId => reports.push(gameId))
    flash.start()
    flash.gameWindowShown('a')
    flash.stop()
    expect(reports).toEqual([])
  })

  test('does nothing with a destroyed window', () => {
    const { window, reports, flash } = setup()
    window.destroyed = true
    flash.start()
    flash.stop()
    expect(window.flashes).toEqual([])
    expect(reports).toEqual([])
  })
})
