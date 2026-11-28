# Цели кластера в правилах

Лампы, каналы, сцены и входные устройства других узлов кластера в языке правил — то, что
видит автор правил. Словарь локальных целей — [`operations.md`](operations.md), решения —
[`ADR-036`](../../../architecture/decisions/ADR-036-cluster-targets-in-the-rule-language.md),
кластер — [`../cluster/README.md`](../cluster/README.md).

**Движок цели кластера пока не исполняет.** Документ с ними компилируется, хранится и
показывается; действие и условие над целью кластера отказывают с причиной
`cluster_target_not_executed`, а триггер на цель кластера не срабатывает. Остальные
действия того же правила и остальные правила документа работают как обычно.

## Четыре цели

| Цель | Адрес | Диапазон |
|---|---|---|
| `cluster.lamp(node, lamp[, adapter=N])` | виртуальная лампа узла | узел `0..7`, лампа `0..63`, адаптер `0..7`, по умолчанию 0 |
| `cluster.channel(n)` | канал кластера | `0..127` |
| `cluster.scene(n)` | сцена кластера | `0..127` |
| `cluster.input(node, device, instance[, adapter=N])` | инстанс входного устройства узла | устройство `0..63`, инстанс `0..31`; можно `dev=`, `inst=` |
| `cluster.input(node, group=G[, type=T])` | группа инстансов узла | группа `0..31`; тип — как у `input(…)` |

Адрес — только числа и только аргументами. Номер этого узла ведёт себя как локальная
цель: `cluster.lamp(0, 6)` на узле 0 — это `lamp(6)`; решает движок при исполнении,
поэтому один документ одинаково компилируется на любом узле.

## Где цель стоит

Цель кластера стоит там же, где её локальный двойник, с теми же хвостами:

```
when cluster.lamp(1, 6) turns on
when cluster.lamp(1, 6).level crosses below 20
when cluster.channel(3) becomes any_on
when cluster.scene(1) recalled
when cluster.input(2, 3, 0) is short_press
when cluster.input(2, group=4, type=button) is press
when cluster.input(2, 5, 0) becomes occupied
when cluster.input(2, 6, 0).light crosses above 400
when cluster.input(2, 7, 0).position changes
if   cluster.lamp(1, 6) is on and cluster.lamp(1, 6).level >= 100
if   cluster.channel(3) all_off and cluster.input(2, 5, 0) is occupied
do   cluster.lamp(1, 6).on(level=200)
     cluster.lamp(1, 6).dim(+8)
     cluster.channel(3).off(hold_hcl=false)
     cluster.scene(1).recall()
     cluster.scene(1).recall(cluster.channel(3))
```

- Лампа берёт все глаголы света `lamp(…)`, канал — глаголы `group(…)`: без
  относительного шага, как у группы.
- Сцена вызывается на всех узлах, где у неё есть часть, или на одном канале.
- Входы кластера — триггеры класса входа: без задержки повтора по умолчанию.

## Что компилятор отвергает

Ошибка называет строку и столбец, как у локальных целей; документ не сохраняется.

| Написано | Ответ компилятора |
|---|---|
| число вне диапазона | `node must be 0..=7, got 8` — у самого числа |
| лишнее или недостающее число | `cluster.lamp takes 2 number(s); write …`, `cluster.lamp needs its lamp: write …` |
| `cluster.lamp(1.6)` | `write a cluster address as separate numbers, …: a dotted 1.6 reads as one decimal number` |
| имя вместо числа | `cluster.lamp takes numbers, not names: another node may rename …` |
| действие входа: `feedback`, `cancel_hold`, `catch_movement` | `cluster.input(…) has no actions` |
| цель кластера у HCL и у локальной сцены | `a cluster target is not taken here` |
| цель кластера как значение: `level=cluster.lamp(1, 6).level` | `a cluster target has no value to read here` |
| `cluster.scene(n).apply()`, `cycle` | `a cluster scene is recalled, never "apply"` |
| `cluster.input device(…) power cycled` | `a device's own events … stay on its node` |
| `cluster.scene(n)` в условии | `cluster.scene(…) is not a condition` |

Ничего, что зависит от другого узла, компилятор не проверяет: есть ли узел, есть ли у
канала запись, привязана ли лампа. Такая цель отказывает при исполнении.

## Как виден отказ

- `GET /api/v1/rules?format=json`: `runtime.last_outcome` — `refused`, или `partial`, если
  рядом исполнились локальные действия; `runtime.last_error` —
  `cluster_target_not_executed`.
- Событие активации в канале `rules` WebSocket: `partial` = 4.
- Сухой прогон `POST /api/v1/rules/{name}/run?dry=1` показывает тот же отказ и ничего не
  записывает.
