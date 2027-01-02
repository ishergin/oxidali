import { api } from '../api/client'
import type { ClusterRecordItem, GroupMatrixRow, KeyTarget, MasterSwitch, Room, RoomTarget, VirtualLamp } from '../api/types'
import type { OptionGroup } from '../components/options'
import { ADAPTER, GROUP_COUNT } from '../format'
import { RECONCILE_MS, useLive, usePoll } from '../hooks'
import { hasLamps } from './cluster-records'
import { countsForItsRoom } from './company-view'
import { levelOf } from './hcl-row-view'
import type { Place } from './key-fields'
import { EVERYTHING } from './key-form'
import { type KeyNames, anyLit, anyOf, burns, isLit, powerForTheNight } from './key-view'
import { type Lamps, isInARoom, isMasterLit, stepsOf } from './masters-view'

const NO_NAMES: ReadonlyMap<number, string> = new Map()
const GROUPS = Array.from({ length: GROUP_COUNT }, (_, group) => group)

export interface Lights {
  names: KeyNames
  forActions: OptionGroup<KeyTarget>[]
  forRooms: OptionGroup<RoomTarget>[]
  forScenes: OptionGroup<KeyTarget>[]
  forTheButton: OptionGroup<Place>[]
  switches: ClusterRecordItem[]
  rooms: readonly Room[]
  masters: readonly MasterSwitch[]
  isLit: (target: KeyTarget) => boolean | null
  burnsAt: (target: RoomTarget) => number | null
  holdsUpTheNight: (target: KeyTarget) => boolean | null
  isRoomLit: (id: number) => boolean | null
  isMasterLit: (id: number) => boolean | null
  isInARoom: (target: RoomTarget) => boolean
  members: ReadonlyMap<number, readonly number[]>
  forMasters: Lamps
}

export function shortOf(lamp: VirtualLamp): number | null {
  return lamp.binding?.physical_short_address ?? null
}

function byId<T>(rows: readonly T[] | undefined, id: (row: T) => number, name: (row: T) => string): ReadonlyMap<number, string> {
  return rows ? new Map(rows.map((row) => [id(row), name(row)])) : NO_NAMES
}

function membersOf(rows: readonly GroupMatrixRow[]): ReadonlyMap<number, readonly number[]> {
  return new Map(GROUPS.map((group) => [group, rows.filter((row) => row.applied[group]).map((row) => row.virtual_lamp_id)]))
}

export function useLights(): Lights {
  const everyLamp = useLive(() => api.virtualLamps(ADAPTER), ['virtual_lamps']).data?.virtual_lamps
  const lamps = everyLamp?.filter((lamp) => shortOf(lamp) !== null)
  const groups = usePoll(() => api.groups(ADAPTER), RECONCILE_MS).data?.groups
  const scenes = usePoll(() => api.scenes(ADAPTER), RECONCILE_MS).data?.scenes
  const matrix = usePoll(() => api.groupMatrix(ADAPTER), RECONCILE_MS).data?.rows
  const channels = usePoll(() => api.clusterRecords('channel').catch(() => []), RECONCILE_MS).data ?? []
  const everyRoom = usePoll(() => api.rooms(), RECONCILE_MS).data?.rooms
  const rooms = everyRoom ?? []
  const masters = usePoll(() => api.masterSwitches(), RECONCILE_MS).data?.master_switches ?? []
  const names: KeyNames = {
    lamps: byId(everyLamp, (lamp) => lamp.virtual_lamp_id, (lamp) => lamp.name),
    shorts: byId(lamps, (lamp) => shortOf(lamp) ?? -1, (lamp) => lamp.name),
    groups: byId(groups, (group) => group.group_id, (group) => group.name),
    scenes: byId(scenes, (scene) => scene.scene_id, (scene) => scene.name),
    channels: byId(channels, (channel) => channel.number, (channel) => channel.name),
    rooms: byId(rooms, (room) => room.id, (room) => room.name),
    masters: byId(masters, (master) => master.id, (master) => master.name),
  }
  const named = (name: string, kind: string, id: number) => name || `${kind} ${id}`
  const lampList = lamps ?? []
  const groupList = groups?.filter((group) => group.member_count_desired > 0) ?? []
  const ownGroups: OptionGroup<RoomTarget> = {
    label: 'Groups',
    options: groupList.map(({ group_id: id, name }) => ({ value: { scope: 'group', adapter_id: ADAPTER, id }, label: named(name, 'group', id) })),
  }
  const ownLamps: OptionGroup<RoomTarget> = {
    label: 'Lamps',
    options: lampList.map(({ virtual_lamp_id: id, name }) => ({ value: { scope: 'virtual_lamp', adapter_id: ADAPTER, id }, label: named(name, 'lamp', id) })),
  }
  const own: OptionGroup<KeyTarget>[] = [ownGroups, ownLamps, { label: 'Everything', options: [{ value: EVERYTHING, label: 'all lamps' }] }]
  const cluster: OptionGroup<RoomTarget> = {
    label: 'Cluster',
    options: channels.filter(hasLamps).map(({ number: id, name }) => ({ value: { scope: 'cluster_channel', id }, label: named(name, 'channel', id) })),
  }
  const forTheButton: OptionGroup<Place>[] = [
    { label: 'Groups', options: groupList.map(({ group_id: address, name }) => ({ value: { scope: 'group', address }, label: named(name, 'group', address) })) },
    { label: 'Lamps', options: lampList.map((lamp) => ({ value: { scope: 'short', address: shortOf(lamp) ?? 0 }, label: lamp.name })) },
    { label: 'Everything', options: [{ value: { scope: 'broadcast' }, label: 'all lamps' }] },
  ]
  const members = membersOf(matrix ?? [])
  const now = { adapter: ADAPTER, power: new Map(lampList.map((lamp) => [lamp.virtual_lamp_id, lamp.state.power])), members }
  const levels = new Map(lampList.map(({ virtual_lamp_id, state }) => [virtual_lamp_id, state.power === 'on' ? state.level : null]))
  const switches = channels.filter((channel) => !hasLamps(channel))
  const lit = (target: KeyTarget) => isLit(target, now)
  const forTheNight = { ...now, power: new Map(lampList.map((lamp) => [lamp.virtual_lamp_id, powerForTheNight(lamp.state)])) }
  const holdsUpTheNight = (target: KeyTarget) => isLit(target, forTheNight)
  const itsRows = (id: number) => (rooms.find((room) => room.id === id)?.rows ?? []).filter((row) => countsForItsRoom(row, rooms, lit))
  const isRoomLit = (id: number) => anyLit(itsRows(id).map(({ target }) => lit(target)))
  const burning = { power: forTheNight.power, members, channels: new Map(channels.map(({ number, state }) => [number, state?.on ?? null])) }
  const isBurning = (target: KeyTarget) => burns(target, burning)
  const ofItsMaster = (id: number) => (rooms.find((room) => room.id === id)?.rows ?? []).filter((row) => !row.nightlight && countsForItsRoom(row, rooms, isBurning))
  const forMasters: Lamps = {
    isRead: everyLamp !== undefined && matrix !== undefined && everyRoom !== undefined,
    isLit: isBurning,
    isRoomLit: (id) => anyOf(ofItsMaster(id).map(({ target }) => isBurning(target))),
    rooms,
  }
  const ofAMaster = (id: number) => {
    const held = masters.find((master) => master.id === id)
    return held ? isMasterLit(stepsOf(held, masters), forMasters) : null
  }
  return {
    names,
    forActions: [...own, cluster],
    forRooms: [ownLamps, ownGroups, cluster],
    forScenes: own,
    forTheButton,
    switches,
    rooms,
    masters,
    isLit: lit,
    burnsAt: (target) => levelOf(target, levels, members),
    holdsUpTheNight,
    isRoomLit,
    isMasterLit: ofAMaster,
    isInARoom: (target) => isInARoom(target, rooms, members),
    members,
    forMasters,
  }
}
