import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonDeed, ButtonStep, KeyAction, KeyRow } from '../src/api/types.js'
import {
  actionOf,
  choiceOf,
  choicesFor,
  deedChoice,
  deedChoicesFor,
  deedFor,
  deedProblem,
  draftOf,
  hexOf,
  draftProblem,
  drafted,
  isUnsaved,
  ownBody,
  owed,
  ownProblem,
  problemOf,
  roomChoice,
  roomChoicesFor,
  roomFor,
  rgbOf,
  ruleToAdd,
  ruleTurnBody,
  saveBody,
  turnChoice,
  turnFor,
  wayOf,
  withCommand,
  withRule,
} from '../src/screens/key-form.js'
import { withFrame } from '../src/screens/key-frames.js'

const lamp = { scope: 'virtual_lamp', adapter_id: 0, id: 1 } as const
const channel = { scope: 'cluster_channel', id: 2 } as const
const everything = { scope: 'broadcast', adapter_id: 0 } as const
const group = { scope: 'group', address: 3 } as const
const toggle: KeyAction = { kind: 'toggle', targets: [lamp, channel], level: null }
const off: ButtonDeed = { repeats: false, condition: { kind: 'always' }, lit: [{ command: 'off', target: group }], dark: [] }
const held: KeyRow = {
  instance: 0,
  gesture: 'short_press',
  action: toggle,
  room: null,
  master: null,
  events_ready: true,
  without_controller: { same: true, simpler: false, outdated: false, unknown_lamp: false, action: off },
  rules: [],
}

test('another action keeps the lamps it can keep', () => {
  assert.deepEqual(actionOf('off', toggle), { kind: 'off', targets: [lamp, channel] })
  assert.deepEqual(actionOf('scene', toggle), { kind: 'scene', targets: [lamp], scene: 0 })
  assert.equal(actionOf('none', toggle), null)
})

test('a scene nobody chose lamps for starts with all of them, ready to save', () => {
  const scene = actionOf('scene', null)
  assert.deepEqual(scene, { kind: 'scene', targets: [everything], scene: 0 })
  assert.equal(problemOf(scene), null)
  assert.deepEqual(actionOf('scene', { ...toggle, targets: [] }), scene)
})

test('a scene does not widen a choice it cannot keep', () => {
  const scene = actionOf('scene', { ...toggle, targets: [channel] })
  assert.deepEqual(scene, { kind: 'scene', targets: [], scene: 0 })
  assert.equal(problemOf(scene), 'Pick a lamp.')
})

test('all lamps of a scene do not pass to an action that would switch them', () => {
  const scene = actionOf('scene', null)
  assert.deepEqual(actionOf('off', scene), { kind: 'off', targets: [] })
  assert.deepEqual(actionOf('off', actionOf('next_scene', scene)), { kind: 'off', targets: [] })
  assert.equal(problemOf(actionOf('commands', scene)), 'Pick a lamp for every command.')
  assert.deepEqual(actionOf('off', { kind: 'scene', targets: [everything, lamp], scene: 0 }), { kind: 'off', targets: [lamp] })
  assert.deepEqual(actionOf('next_scene', scene), { kind: 'next_scene', targets: [everything], scenes: [0, 1] })
  assert.deepEqual(actionOf('off', { ...toggle, targets: [everything] }), { kind: 'off', targets: [everything] })
})

test('dimming is offered only for a hold', () => {
  const dims = ['dim_up', 'dim_down', 'dim']
  const offered = (gesture: string) => choicesFor(gesture).flatMap(([kind]) => (dims.includes(kind) ? [kind] : []))
  assert.deepEqual([offered('short_press'), offered('long_press_start')], [[], dims])
  const alone = (gesture: string) => deedChoicesFor(gesture).flatMap(([kind]) => (dims.includes(kind) ? [kind] : []))
  assert.deepEqual([alone('short_press'), alone('long_press_start')], [[], dims])
})

test('the action that goes by the clock is named only where a key has it', () => {
  const named = (...held: ('night' | 'toggle')[]) => choicesFor('short_press', held).some(([kind]) => kind === 'night')
  assert.deepEqual([named(), named('toggle'), named('toggle', 'night')], [false, false, true])
})

test('lamps are dimmed one way by a repeated list, and the form reads it back', () => {
  const lamps = [everything, { scope: 'group', adapter_id: 0, id: 3 }] as const
  const up = actionOf('dim_up', { kind: 'off', targets: [...lamps] })
  assert.deepEqual(up, {
    kind: 'commands',
    depends_on: lamps[0],
    lit: lamps.map((target) => ({ command: 'up', target })),
    dark: lamps.map((target) => ({ command: 'on_and_step_up', target })),
    repeats: true,
  })
  const down = actionOf('dim_down', up)
  assert.deepEqual(down, { kind: 'commands', depends_on: null, lit: lamps.map((target) => ({ command: 'down', target })), dark: [], repeats: true })
  assert.deepEqual([up, down, actionOf('off', down)].map(choiceOf), ['dim_up', 'dim_down', 'off'])
  assert.deepEqual(actionOf('off', down), { kind: 'off', targets: lamps }, 'the lamps are kept')
  assert.equal(actionOf('commands', up), up, 'and its commands can be written further by hand')
  assert.equal(problemOf(actionOf('dim_up', null)), 'Pick a lamp.')
  assert.equal(choiceOf(actionOf('dim_up', null)), 'dim_up')
})

test('a list that is not exactly the one-way dimming stays a list of commands', () => {
  const up = actionOf('dim_up', { kind: 'off', targets: [everything] }) as Extract<KeyAction, { kind: 'commands' }>
  const others: KeyAction[] = [
    { ...up, repeats: false },
    { ...up, dark: [] },
    { ...up, depends_on: null },
    { ...up, lit: [...up.lit, { command: 'down', target: everything }] },
    { ...up, dark: [{ command: 'last_active', target: everything }] },
    { ...up, depends_on: null, lit: [{ command: 'down', target: everything }, { command: 'down', target: everything }], dark: [] },
  ]
  assert.deepEqual(others.map(choiceOf), others.map(() => 'commands'))
})

test('the lamps a list names are kept by the action that takes its place, each once and no more than a key holds', () => {
  const lamp = (id: number) => ({ scope: 'virtual_lamp', adapter_id: 0, id }) as const
  const list = (lit: number[], dark: number[]): KeyAction => ({
    kind: 'commands',
    depends_on: null,
    lit: lit.map((id) => ({ command: 'on_and_step_up', target: lamp(id) })),
    dark: [{ command: 'pause', pause_ms: 100 }, ...dark.map((id) => ({ command: 'off', target: lamp(id) }))],
    repeats: true,
  })
  assert.deepEqual(actionOf('off', list([1, 2], [2, 3])), { kind: 'off', targets: [lamp(1), lamp(2), lamp(3)] })
  assert.equal(choiceOf(actionOf('dim_up', list([1], []))), 'dim_up')
  assert.deepEqual(actionOf('off', list([1, 2, 3, 4, 5], [6, 7, 8, 9])), { kind: 'off', targets: [1, 2, 3, 4, 5, 6, 7, 8].map(lamp) })
  const own = (id: number) => ({ scope: 'short', address: id }) as const
  const deed: ButtonDeed = { repeats: false, condition: { kind: 'always' }, lit: [{ command: 'max', target: own(1) }, { command: 'up', target: own(4) }], dark: [] }
  assert.deepEqual(deedFor('off', deed)?.lit, [1, 4].map((id) => ({ command: 'off', target: own(id) })))
})

test('a form that says too little names what is missing', () => {
  assert.equal(problemOf(toggle), null)
  assert.equal(problemOf({ ...toggle, targets: [] }), 'Pick a lamp.')
  assert.match(problemOf({ kind: 'next_scene', targets: [], scenes: [1] }) ?? '', /two scenes/)
  const list: KeyAction = { kind: 'commands', depends_on: null, lit: [{ command: 'max' }], dark: [], repeats: false }
  assert.match(problemOf(list) ?? '', /every command/)
  assert.equal(problemOf({ ...list, lit: [{ command: 'pause', pause_ms: 1 }] }), null)
  assert.match(problemOf({ ...list, lit: [] }) ?? '', /Add a command/)
  assert.equal(deedProblem({ ...off, lit: [{ command: 'raw16', frame: 'FE00', twice: false }] }), null)
  assert.match(deedProblem({ ...off, lit: [{ command: 'max' }] }) ?? '', /every command/)
})

test('a draft is unsaved only while it differs from the key', () => {
  const draft = draftOf(held)
  assert.equal(isUnsaved(draft, held), false)
  assert.equal(isUnsaved({ ...draft, action: null }, held), true)
  assert.equal(isUnsaved({ ...draft, same: false }, held), true)
  assert.equal(isUnsaved(draftOf(undefined), undefined), false)
  assert.equal(isUnsaved({ action: null, room: null, master: null, same: false, deed: null }, undefined), false)
  assert.equal(isUnsaved({ action: null, room: null, master: null, same: false, deed: null }, held), true)
})

test('a save says whether the button follows, and a standard button is sent no part of its own', () => {
  const draft = draftOf(held)
  assert.deepEqual(saveBody(draft, true), { action: toggle, without_controller: { same: true } })
  assert.deepEqual(saveBody({ ...draft, same: false }, true), { action: toggle, without_controller: { same: false, action: off } })
  assert.deepEqual(saveBody(draft, false), { action: toggle })
  assert.deepEqual(ownBody({ action: null, room: null, master: null, same: false, deed: off }, held), { action: toggle, without_controller: { same: false, action: off } })
  assert.deepEqual(ownBody({ action: null, room: null, master: null, same: false, deed: null }, undefined), { action: null, without_controller: { same: false, action: null } })
})

test('commands that depend on nothing are sent as one list', () => {
  const step = { command: 'max', target: lamp }
  const list: KeyAction = { kind: 'commands', depends_on: null, lit: [step], dark: [step], repeats: false }
  assert.deepEqual(saveBody({ action: list, room: null, master: null, same: true, deed: null }, false).action, { ...list, dark: [] })
  const asked = { ...list, depends_on: lamp }
  assert.deepEqual(saveBody({ action: asked, room: null, master: null, same: true, deed: null }, false).action, asked)
})

test('the last command of a button that acts itself is changed and not cleared', () => {
  assert.equal(ownProblem(null, true), 'The button needs at least one command.')
  assert.deepEqual([ownProblem(null, false), ownProblem(off, true)], [null, null])
  assert.equal(ownProblem({ ...off, lit: [] }, true), 'Pick a lamp.')
})

test('an action that becomes a rule leaves the button what it does alone', () => {
  assert.deepEqual(ruleTurnBody(held), { action: null, without_controller: { same: false, action: off } })
  assert.deepEqual(ruleTurnBody({ ...held, without_controller: null }), { action: null })
  assert.equal(withRule('', 'rule "a" {}\n'), 'rule "a" {}\n')
  assert.equal(withRule('rule "b" {}\n\n', 'rule "a" {}\n'), 'rule "b" {}\n\nrule "a" {}\n')
})

test('another command keeps the lamp and takes the operand of its own', () => {
  const step = { command: 'level', target: lamp, level: 9 }
  assert.deepEqual(withCommand(step, 'off', undefined), { command: 'off', target: lamp })
  assert.deepEqual(withCommand(step, 'scene', undefined), { command: 'scene', target: lamp, scene: 0 })
  assert.deepEqual(withCommand(step, 'pause', undefined), { command: 'pause', pause_ms: 500 })
  assert.deepEqual(withCommand({ command: 'pause', pause_ms: 5 }, 'max', channel), { command: 'max', target: channel })
})

test('what the button does alone changes its kind and keeps its lamps', () => {
  assert.equal(deedChoice(off), 'off')
  const toggled = deedFor('toggle', off)
  assert.deepEqual(toggled?.condition, { kind: 'lamp', target: group })
  assert.deepEqual(toggled?.dark, [{ command: 'last_active', target: group }])
  assert.deepEqual(deedFor('commands', off), off)
  assert.deepEqual(deedFor('commands', toggled), toggled, 'both branches stay')
  assert.equal(deedFor('none', off), null)
  assert.equal(deedChoice(deedFor('on', null)), 'on')
})

test('a colour is three channels that never carry the mask', () => {
  assert.deepEqual(rgbOf('#ff8000'), [254, 128, 0])
  assert.equal(hexOf([254, 128, 0]), '#fe8000')
})

const KEY = 'key s5-i0 short_press'
const RULE = `rule "${KEY}" {\n  when input(dev=5, inst=0, adapter=0) is short_press\n  do   light.off(broadcast)\n}\n`

test('a second rule for the same key gets a name of its own, and an identical one is not added again', () => {
  assert.equal(ruleToAdd('', RULE, KEY), RULE)
  assert.equal(ruleToAdd(withRule('rule "b" {}', RULE), RULE, KEY), null)
  const other = RULE.replace('light.off', 'light.on')
  const second = ruleToAdd(RULE, other, KEY)
  assert.equal(second, other.replace(KEY, `${KEY} (2)`))
  assert.equal(ruleToAdd(withRule(RULE, second ?? ''), other, KEY), null)
})

test('a key of two rules and a timer is renamed as a whole', () => {
  const pair = `rule "${KEY}" {\n  do   timer("${KEY} off").restart(2min)\n}\nrule "${KEY} off" {\n  when timer("${KEY} off") fires\n}\n`
  const taken = `rule "${KEY} off" {}`
  assert.equal(ruleToAdd(taken, pair, KEY), pair.replaceAll(KEY, `${KEY} (2)`))
})

test('a key whose save was not finished asks to be saved again', () => {
  const alone = held.without_controller
  assert.ok(alone)
  assert.equal(owed(held), null)
  assert.equal(owed(undefined), null)
  assert.match(owed({ ...held, events_ready: false }) ?? '', /Events are not set up/)
  assert.match(owed({ ...held, without_controller: { ...alone, outdated: true } }) ?? '', /older version/)
  assert.equal(owed({ ...held, action: null, events_ready: false }), null, 'saving nothing opens nothing')
})

test('a draft stands in the list in the place of its key', () => {
  const place = { instance: 0, gesture: 'short_press' }
  const other = { ...held, instance: 1 }
  const draft = { ...draftOf(held), action: null, same: false }
  const [kept, shown] = drafted([held, other], place, draft)
  assert.equal(kept, other)
  assert.deepEqual([shown.action, shown.without_controller?.action, shown.without_controller?.same], [null, off, false])
  assert.equal(drafted([], place, { ...draftOf(undefined), action: toggle }).length, 1)
})

test('the button takes a frame of the right length that endangers nobody', () => {
  const frame = (command: string, typed: string) => deedProblem({ ...off, lit: [withFrame(withCommand({ command: 'off' }, command, group), typed)] })
  assert.match(frame('raw16', '') ?? '', /4 hex digits/)
  assert.match(frame('raw24', 'FFFE') ?? '', /6 hex digits/)
  assert.match(frame('raw16', 'FEGG') ?? '', /hex/)
  for (const good of ['FE00', 'ff 05', 'FF20', '8080', 'A380']) assert.equal(frame('raw16', good), null, good)
  for (const bad of ['A500', 'A700', 'B703', 'FF80', '0180']) assert.match(frame('raw16', bad) ?? '', /addresses/, bad)
  for (const good of ['FFFE00', 'C13005', '01000A', 'FEFE1D']) assert.equal(frame('raw24', good), null, good)
  for (const bad of ['FFFE1D', '01FE14', 'C10100', 'C10200', 'C10803']) assert.match(frame('raw24', bad) ?? '', /addresses/, bad)
})

test('a frame that changes settings goes twice, whatever was chosen', () => {
  const twice = (command: string, frame: string, before = false) => withFrame({ command, frame: '', twice: before }, frame).twice
  for (const setting of ['FF20', 'FF2D', '0181']) assert.equal(twice('raw16', setting), true, setting)
  for (const plain of ['FE20', 'FF05', 'FF90', 'A320']) assert.equal(twice('raw16', plain), false, plain)
  for (const setting of ['FFFE10', '010061', '010001']) assert.equal(twice('raw24', setting), true, setting)
  for (const plain of ['FFFE30', '010080', 'C13061', '02FE10']) assert.equal(twice('raw24', plain), false, plain)
  assert.equal(twice('raw16', 'FF05', true), true)
  const typed = (...frames: string[]) => frames.reduce((step, frame) => withFrame(step, frame), { command: 'raw16', frame: '', twice: false } as ButtonStep)
  assert.equal(typed('FF20', 'FF05').twice, false, 'edited into an ordinary frame')
  assert.equal(typed('FF20', 'FF2', 'FF', 'FF05').twice, false, 'through a shorter one')
  assert.equal(typed('FF05', 'FF20').twice, true)
})

test('eight commands are what the button holds, and a repeated list has no pauses', () => {
  const lamps = Array.from({ length: 5 }, (_, address) => ({ scope: 'group', address }) as const)
  const warm = deedFor('temperature', { ...off, lit: lamps.map((target) => ({ command: 'off', target })) })
  assert.ok(warm)
  assert.equal(deedProblem(warm), null)
  const lit = lamps.flatMap((target) => [{ command: 'temperature', target, mirek: 333 }, { command: 'level', target, level: 9 }])
  assert.match(deedProblem({ ...warm, lit }) ?? '', /eight commands/)
  const paused = { ...off, lit: [...off.lit, { command: 'pause', pause_ms: 5 }] }
  assert.equal(deedProblem(paused), null)
  assert.match(deedProblem({ ...paused, repeats: true }) ?? '', /no pauses/)
})

test('a turn offers what a knob changes and nothing a key does', () => {
  assert.deepEqual(choicesFor('turn').map(([kind]) => kind), ['turn_brightness', 'turn_temperature', 'turn_colour'])
  assert.deepEqual(choicesFor('push_and_turn'), choicesFor('turn'))
  assert.ok(!choicesFor('short_press').some(([kind]) => kind.startsWith('turn')))
})

test('a turn between two equal temperatures is not a turn', () => {
  const turn = actionOf('turn_temperature', toggle)
  assert.equal(problemOf(turn), null)
  assert.match(problemOf(turn && { ...turn, from_kelvin: 3000, to_kelvin: 3000 } as KeyAction) ?? '', /differ/)
})

test('a turn of the button keeps its lamps and its way when it changes something else', () => {
  const bright = turnFor('turn_brightness', null)
  assert.equal(turnChoice(bright), 'turn_brightness')
  assert.equal(turnFor('own', bright), bright)
  assert.equal(turnFor('none', bright), null)
  const other: ButtonDeed = { ...off, back: off }
  assert.equal(turnChoice(other), 'own')
})

test('the commands of the way back are checked too', () => {
  const back: ButtonDeed = { ...off, lit: [{ command: 'off' }] }
  assert.match(deedProblem({ ...off, back }) ?? '', /every command/)
  assert.equal(deedProblem({ ...off, back: off }), null)
})

const hall = { room_id: 1, verb: 'toggle' } as const
const ledByHall: KeyRow = { ...held, action: { kind: 'commands', depends_on: lamp, lit: [], dark: [], repeats: false }, room: hall }

test('a room and its night are offered to a press, dimming to a hold, and nothing to a knob', () => {
  assert.deepEqual(roomChoicesFor('short_press', true).map(([choice]) => choice), ['room', 'good_night', 'good_morning'])
  assert.deepEqual(roomChoicesFor('long_press_start', true).map(([choice]) => choice), ['room', 'room_dim_up', 'room_dim_down', 'room_dim', 'good_night', 'good_morning'])
  assert.deepEqual(roomChoicesFor('long_press_start', false).map(([choice]) => choice), ['good_night', 'good_morning'], 'without a room only the house is left')
  assert.deepEqual(roomChoicesFor('turn', true), [])
})

test('another way of a key keeps its room, and the first room is taken by a key that had none', () => {
  assert.deepEqual(roomFor('room', null, 4), { room_id: 4, verb: 'toggle' })
  assert.deepEqual(roomFor('room_dim', { room_id: 2, verb: 'on' }, 4), { room_id: 2, verb: 'dim' })
  assert.deepEqual(roomFor('room', { room_id: 2, verb: 'dim' }, 4), { room_id: 2, verb: 'toggle' })
  for (const verb of ['dim_up', 'dim_down', 'dim'] as const) {
    const choice = roomChoice({ room_id: 2, verb })
    assert.deepEqual(roomFor(choice, { room_id: 2, verb: 'on' }, 4), { room_id: 2, verb }, 'the choice and the verb name each other')
    assert.deepEqual(roomFor('room', { room_id: 2, verb }, 4), { room_id: 2, verb: 'toggle' })
  }
  assert.deepEqual(roomFor('room', { room_id: 2, verb: 'off' }, 4), { room_id: 2, verb: 'off' })
  assert.deepEqual((['toggle', 'on', 'off', 'usual_on'] as const).map(wayOf), ['toggle', 'on', 'off', 'on'])
})

test('a key of the night turns it in the whole house until a room is chosen', () => {
  assert.deepEqual(roomFor('good_night', null, 4), { room_id: null, verb: 'good_night' })
  assert.deepEqual(roomFor('good_night', { room_id: 2, verb: 'toggle' }, 4), { room_id: null, verb: 'good_night' })
  assert.deepEqual(roomFor('good_morning', { room_id: 2, verb: 'good_night' }, 4), { room_id: 2, verb: 'good_morning' })
  assert.deepEqual(roomFor('room', { room_id: null, verb: 'good_night' }, 4), { room_id: 4, verb: 'toggle' })
  assert.deepEqual(roomFor('room_dim', { room_id: null, verb: 'good_morning' }, 4), { room_id: 4, verb: 'dim' })
  assert.deepEqual((['toggle', 'on', 'off', 'usual_on', 'dim', 'good_night', 'good_morning'] as const).map((verb) => roomChoice({ room_id: 1, verb })), ['room', 'room', 'room', 'room', 'room_dim', 'good_night', 'good_morning'])
})

test('a key of a room is saved by its room alone, and what the button does itself does not lose it', () => {
  const draft = draftOf(ledByHall)
  assert.deepEqual(draft.room, hall)
  assert.equal(draftProblem({ ...draft, action: null }), null, 'the controller works the action out')
  assert.deepEqual(saveBody(draft, false), { room: hall, replace: true })
  assert.deepEqual(saveBody(draft, true), { room: hall, replace: true, without_controller: { same: true } })
  assert.deepEqual(ownBody({ ...draft, deed: null }, ledByHall), { room: hall, replace: true, without_controller: { same: false, action: null } })
  assert.deepEqual(saveBody({ ...draft, room: null, action: toggle }, false), { action: toggle }, 'an action takes the key out of the room')
})

test('a draft of a room differs by its room and not by the action the controller made of it', () => {
  const draft = draftOf(ledByHall)
  assert.equal(isUnsaved(draft, ledByHall), false)
  assert.equal(isUnsaved({ ...draft, action: null }, ledByHall), false)
  assert.equal(isUnsaved({ ...draft, room: { room_id: 1, verb: 'on' } }, ledByHall), true)
  assert.equal(isUnsaved({ ...draft, room: { room_id: 2, verb: 'toggle' } }, ledByHall), true)
  assert.equal(isUnsaved({ ...draft, room: null }, ledByHall), true)
  assert.equal(isUnsaved({ ...draftOf(undefined), room: hall }, undefined), true)
  assert.deepEqual(drafted([ledByHall], ledByHall, { ...draft, room: null, action: toggle })[0].room, null)
})
