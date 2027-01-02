import type { ButtonCounters, ButtonStatistics } from '../api/types.js'
import { notYetText } from '../components/loaded-view.js'

const FULL = 0xffffffff

export type CountRow = { name: string; hint: string; value: number; meaning: string | null }
export type CountGroup = { title: string; rows: CountRow[] }

export function countText(value: number): string {
  const digits = String(value).replace(/\B(?=(\d{3})+$)/g, ' ')
  return value >= FULL ? `${digits} or more` : digits
}

export function countedMs(read: ButtonStatistics): number | null {
  return read.counted_s === null ? null : read.counted_s * 1_000
}

export function noCounters(read: ButtonStatistics | null, error: string | null = null): string | null {
  if (read === null) return notYetText('the counters', error)
  if (read.supported === false)
    return 'The firmware of this button does not count. Everything else works as before; a newer firmware adds the counters.'
  return read.counters === null ? 'The counters of this button have not been read yet.' : null
}

const plain = (name: string, value: number, hint: string): CountRow => ({ name, hint, value, meaning: null })

const trouble = (name: string, value: number, hint: string, meaning: string): CountRow => ({
  name,
  hint,
  value,
  meaning: value > 0 ? meaning : null,
})

function controllerRows({ controller, actions_executed }: ButtonCounters): CountRow[] {
  return [
    plain('Controller answered', controller.answers, 'The button asked after a press and left the work to the controller.'),
    trouble(
      'Controller was silent',
      controller.silences,
      'After the second silence in a row the button acts itself.',
      'Nobody answered the button in time. Check that the controller was running and that its control of the lamps was on.',
    ),
    plain('Done by the button itself', actions_executed, 'Its own commands to the lamps, without the controller.'),
  ]
}

function lostRows({ discarded }: ButtonCounters): CountRow[] {
  return [
    trouble(
      'Events never sent',
      discarded.events,
      'Presses and turns the button could not tell in time.',
      'The controller never got these messages: the line had no power, stayed busy too long, or the keys were pressed faster than the line can carry.',
    ),
    trouble(
      'Own actions dropped',
      discarded.actions,
      'Its own part of a press that the button gave up or left unfinished. Steps of a turn or a hold that run together while the line is busy are not counted.',
      'Too many presses came at once, or the line had no power or stayed busy. A controller that heard the event still did its work.',
    ),
  ]
}

function lineRows({ trouble: line }: ButtonCounters): CountRow[] {
  return [
    trouble(
      'Transmissions cut short',
      line.lost,
      'A frame of the button that did not reach the line whole.',
      'The button tries again, so a few of these lose nothing. A number that grows with every press means a crowded line or bad wiring.',
    ),
    plain('Sent again', line.repeated, 'Begun right after a cut one: the same message, or the next if that one was given up.'),
    plain('Collisions', line.collisions, 'Another device spoke at the same moment.'),
    plain('Gave way', line.yielded, 'In a collision the button fell silent and let the other finish.'),
  ]
}

function trafficRows({ received, sent }: ButtonCounters): CountRow[] {
  return [
    plain('Frames heard', received.frames, 'Everything on the line, for any device.'),
    plain('Commands to this button', received.commands, 'Reading these counters adds to them.'),
    plain('Questions to this button', received.queries, 'Reading these counters adds to them.'),
    plain('Frames sent', sent.frames, 'All of the four below.'),
    plain('Events', sent.events, 'Presses and turns told to the controller.'),
    plain('Answers', sent.answers, 'Replies to the controller and to other masters.'),
    plain('Commands to lamps', sent.commands, 'Sent when the button acts itself.'),
    plain('Questions', sent.queries, 'Whether a controller is there, and whether a lamp is lit.'),
  ]
}

export function countGroups(counters: ButtonCounters): CountGroup[] {
  return [
    { title: 'Controller', rows: controllerRows(counters) },
    { title: 'Lost presses', rows: lostRows(counters) },
    { title: 'Trouble on the line', rows: lineRows(counters) },
    { title: 'Traffic', rows: trafficRows(counters) },
  ]
}
