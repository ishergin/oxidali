import type {
  ClusterGroupMap,
  ClusterInfo,
  ClusterLamp,
  ClusterNode,
  ClusterNodePart,
  ClusterRecord,
  ClusterSettings,
  ClusterStatus,
} from '../api/types'
import type { FieldErr, Outcome, What } from './cluster-apply'
import type { Draft, Kind, LocalInfo, OwnParts, Records } from './cluster-records'

export interface World {
  at: number
  settings: ClusterSettings
  info: ClusterInfo | null
  records: Records
  own: OwnParts
  all: OwnParts
  unread: Record<Kind, number[]>
  infoUnread: boolean
  locals: Record<Kind, LocalInfo[]>
}

export interface RowErr {
  text: string
  settings: boolean
}

export interface NodeAux {
  map: ClusterGroupMap | null
  lamps: ClusterLamp[] | null
}

export type Errs = Record<string, Partial<Record<What, FieldErr>>>

export interface Ctx {
  world: World
  kind: Kind
  me: number
  readOnly: boolean
  busy: boolean
  status: ClusterStatus | null
  draft: Draft
  edit: (fn: (d: Draft) => Draft, key: string) => void
  errs: Errs
  setErr: (key: string, what: What, text: string) => void
  outcomes: Outcome[]
  progress: Record<string, string>
  rowErr: Record<string, RowErr>
  command: (rec: ClusterRecord, title: string, send: () => Promise<unknown>) => void
  armed: string | null
  tap: (key: string, act: () => void) => void
  reload: () => void
  isOpen: (n: number) => boolean
  toggle: (n: number) => void
  openRow: (n: number) => void
  aux: (node: number) => NodeAux
  want: (nodes: number[]) => void
  names: (node: number, id: number) => string
  removePart: (rec: ClusterRecord | null, node: number, part: ClusterNodePart) => void
  writeAgain: (rec: ClusterRecord, node: number, ids: number[]) => void
  expect: (number: number, nonce: number) => void
}

export function statusNode(ctx: Ctx, node: number): ClusterNode | null {
  return ctx.status?.nodes.find((n) => n.node === node) ?? null
}

export function silentNode(ctx: Ctx, node: number): boolean {
  if (node === ctx.me) return false
  return statusNode(ctx, node)?.heard === false
}
