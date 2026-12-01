# Экран: Settings → Home Assistant

Настройки моста MQTT / Home Assistant и публикация каналов и сцен кластера одной страницей
(`#/settings/home-assistant`).

**Границы:** контракт — [`../rest-api/resources/settings-home-assistant.md`](../rest-api/resources/settings-home-assistant.md);
мост — [`../runtime-modules/mqtt-home-assistant/README.md`](../runtime-modules/mqtt-home-assistant/README.md);
лицо кластера — [`../runtime-modules/cluster/home-assistant-face.md`](../runtime-modules/cluster/home-assistant-face.md);
карточка — `web/design-system/screens/settings-home-assistant.html`.

## Страница

Одна страница без вкладок и одна полоса Apply внизу: правки копятся в черновике по
полям, полоса считает несохранённые поля и называет их, Discard возвращает сохранённое.
Черновик побеждает опрос только в своих полях: остальные поля и строка подключения
следуют за контроллером, а поле, которое контроллер догнал, из черновика выпадает.
Apply сверяет черновик со свежим чтением и отправляет только то, что ещё отличается;
пока Apply идёт, правки не принимаются. Пустой пароль — не правка: сохранённый остаётся.

- **Integration** — `enabled` и строка подключения (`broker_url_view`).
- **Cluster** — переключатель «Publish the cluster’s channels and scenes»
  (`show_cluster`). Подсказка: их публикует устройством «DALI cluster» живой узел с
  наименьшим номером, у которого переключатель включён; свои лампы, группы, сцены и входы
  каждый узел публикует всегда. Пока кластер на этом узле выключен (`own.state` = `off`),
  переключатель отключён, а подсказка называет причину и ведёт на Settings → Cluster;
  сохранённое значение остаётся видно, а несохранённое переключение, если кластер
  выключился, из черновика выпадает.
- **Publisher** — какой узел публикует каналы и сцены кластера, из
  `own.home_assistant_face`, пока кластер включён:

| Состояние | Строка | Тон |
|---|---|---|
| `publishing` | «This controller» | `ok` |
| `another_node_publishes` | «Node N» | — |
| `pending` | «Waiting to hear the cluster» | — |
| `off` | «Nobody» | — |

  Без номера узла строка говорит «Another node». Та же строка стоит на Settings →
  Cluster под меткой «Home Assistant publisher» со ссылкой сюда.
- **Broker**, **Topics and identity**, **Publishing** — брокер, пароль только на запись,
  префиксы, `controller_id` (символы вне безопасного для топика набора подсвечены и
  закрывают Apply), QoS, retain, выставление устройств ввода и ручной переанонс
  discovery операцией.

## Резервная плата

Слайс настроек Home Assistant стэндбай забирает с активной платы. На резервной плате
(роль из заголовка ответа `X-Dali2rust-Role`) страница только для чтения: поля
показывают то, что прислала активная плата, приглушены и отключены, ссылки работают; черновик
отбрасывается; полосы Apply нет, переанонс отключён, а баннер говорит, что настройки
приходят с активной платы раз в 30 с, и ведёт на неё по `peer_url` настроек
отказоустойчивости. Ресурс настроек своего `read_only` не несёт.

## Живые данные

Настройки читаются опросом. Строка лица и доступность переключателя берутся из статуса
кластера: кадр `ClusterStatus` канала `cluster` WebSocket с телом `/api/v1/cluster`,
без сокета — опрос ([`websocket.md`](websocket.md)); хранилище статуса общее с
Settings → Cluster и сайдбаром (`web/app/src/cluster-feed.ts`). Поэтому смена
публикующего узла видна без перезагрузки. `home_assistant.cluster_face` ресурса `/api/v1/controller` —
то же состояние, экран его не читает.
