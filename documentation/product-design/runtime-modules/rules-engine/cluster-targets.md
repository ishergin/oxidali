# Цели кластера в правилах

Лампы, каналы, сцены и входные устройства других узлов кластера в языке правил — то, что
видит автор правил. Словарь локальных целей — [`operations.md`](operations.md), решения —
[`ADR-036`](../../../architecture/decisions/ADR-036-cluster-targets-in-the-rule-language.md),
кластер — [`../cluster/README.md`](../cluster/README.md).

## Четыре цели

| Цель | Адрес |
|---|---|
| `cluster.lamp(node, lamp[, adapter=N])` | виртуальная лампа узла; адаптер по умолчанию 0 |
| `cluster.channel(n)` | канал кластера |
| `cluster.scene(n)` | сцена кластера |
| `cluster.input(node, device, instance[, adapter=N])` | инстанс входного устройства узла; можно `dev=`, `inst=` |
| `cluster.input(node, group=G[, type=T][, adapter=N])` | группа инстансов узла; тип — как у `input(…)` |

Адрес — только числа и только аргументами: сначала числа, потом именованные аргументы.
Диапазоны — номера узлов, каналов и сцен кластера и адреса лампы и входа на узле — задаёт
`dali2rust-domain`, и ошибка компиляции называет диапазон у самого числа. Номер этого узла ведёт себя как локальная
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

## Как цель исполняется

- Действие уходит в кластер командой класса «правила» с глубиной цепочки. Лампа своего
  узла (`cluster.lamp(k, …)`, где `k` — номер этого узла в настройках кластера) — это
  локальная `lamp(…)`, в сеть ничего не уходит; так же вход своего узла.
- Условие читает кэш соседей. Неизвестное или устаревшее значение — условие ложно;
  сухой прогон называет причину.
- Триггер на лампу или канал срабатывает на переход от известного значения к другому
  известному; первое появление лампы или её возвращение после тишины — не переход.
  Перемена и её откат между двумя чтениями кэша не видны. `cluster.scene(n) recalled`
  слышит вызов сцены кластера с любого узла, этот узел включая.
- `toggle`, относительный уровень и шаг читают текущее состояние; неизвестное — отказ.
  `toggle` канала решает по горящим частям.
- Цепочка правил через узлы режется на пятой активации, как локальная: глубина едет в
  кадре команды, а команда каналу или сцене помечает каждый узел с её частью, так что ответ
  соседа через состояние его ламп тоже углубляет цепочку. Не ловится цепочка через
  оператора, Home Assistant или чужого мастера, цепочка медленнее окна цепочки и два узла,
  чьи правила командуют только своими лампами и слышат друг друга только по объявленному
  состоянию: такой круг сдерживает лишь cooldown.
- Команда правила своей группе уходит в кластер, только если включён источник `rules`
  пересылки (`forward_rules`, по умолчанию выключен).
- На резервном контроллере пары триггеры кластера не срабатывают и команды не уходят.

## Что компилятор отвергает

Ошибка называет строку и столбец, как у локальных целей; документ не сохраняется.

| Написано | Ответ компилятора |
|---|---|
| число вне диапазона | `node must be 0..=…, got …` — у самого числа |
| число после именованного аргумента | `write the numbers before the named arguments` |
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

Причины: `controller_passive`, `cluster_off`, `cluster_no_address`,
`cluster_not_running`, `cluster_busy`, `cluster_command_unsupported`,
`cluster_target_unknown`, `cluster_state_unknown`, `cluster_node_silent`,
`cluster_send_failed`, `lamp_not_shared` — действие лампе соседа, которая не лампа
кластера; её триггер и условие работают. Ни одна не ошибка компиляции.

- `GET /api/v1/rules?format=json`: `runtime.last_outcome` — `refused`, или `partial`, если
  рядом исполнились другие действия; `runtime.last_error` — причина.
- Событие активации в канале `rules` WebSocket: `partial` — код причины, `cause` — её
  имя. Отказ, который кластер даёт позже (`cluster_busy`, нет части), приходит туда же,
  когда придёт подтверждение.
- Сухой прогон `POST /api/v1/rules/{name}/run?dry=1` показывает тот же отказ и ничего не
  записывает.
- Число команд кластера от правил — `rules.cluster_commands_published` в
  `/api/v1/stats`, обрезанные цепочки — `rules.chain_depth_exceeded`.
