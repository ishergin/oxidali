# Ресурс: каналы кластера без ламп

Канал кластера с `kind: switch` — общий выключатель: у него есть только состояние «включён или
выключен», одно на все узлы. Записи, номера и маршруты у него те же, что у канала с лампами
([`cluster.md`](cluster.md)); здесь — чем он отличается.

**Границы:** как узлы сходятся на одном значении —
[`shared-switch.md`](../../runtime-modules/cluster/shared-switch.md); светодиод клавиши, который его
показывает и переключает, — [`input-device-keys.md`](input-device-keys.md#светодиод-клавиши). BDD —
[`cluster-switch.feature`](../../../../tests/dali2rust-bdd/features/cluster/cluster-switch.feature).

- `POST /api/v1/cluster/channels` с `"kind": "switch"` создаёт выключатель; без поля — канал с лампами.
  Вид несёт каждая запись канала в списках и ответах, и потом он не меняется.
- `state` записи — той же формы; `on` — состояние выключателя, `null`, пока узел его не знает, а `lit`,
  `known`, `members` и `parts_unknown` — нули. Когда его переключили, приходит кадр `ClusterLamps`
  ([`websocket-payloads.md`](websocket-payloads.md)).
- `PUT …/channels/{number}/target-state` принимает `power` без уровня и цвета и `recall: max_level`, то
  есть «включить». Состояние меняется сразу и на узле, который соседей не слышит; кластер должен
  быть включён. Переключить может и клавиша, правило и Home Assistant.
- Частей и ламп у него нет.

## Ошибки

| Случай | Ответ |
|---|---|
| Неизвестный `kind` канала в `POST` | `422 invalid_value` |
| `kind` в `PATCH` канала | `422 unsupported_field` |
| `kind` у сцены | `400 unknown_field` |
| `PUT` части или состава ламп называет выключатель | `409 conflict`, `message: cluster_channel_is_a_switch` |
| Команда с уровнем, цветом, `dim`, `min_level` или вызовом сцены на этот канал | `409 conflict`, `message: cluster_command_unsupported` |
| Команда на резервной плате | `409 controller_standby` |
| Кластер выключен | `409 conflict`, `message: cluster_off` |
