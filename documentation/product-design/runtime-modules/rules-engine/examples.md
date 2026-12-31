# Правила: разобранные примеры

Целые правила для обычных задач дома. Что умеет каждый глагол и условие —
[`operations.md`](operations.md), как правила исполняются — [`README.md`](README.md).

**Одна кнопка на всё** — короткое нажатие переключает, удержание диммирует, двойное
включает на полную:

```
rule "коридор: вкл/выкл" {
  when input(dev=3, inst=0) is short_press
  do   lamp("коридор").toggle()
}

rule "коридор: диммирование" {
  when input(dev=3, inst=0) is long_press_repeat
  do   lamp("коридор").dim_up()           # UP на каждом повторе
}

rule "коридор: полный свет" {
  when input(dev=3, inst=0) is double_press
  do   lamp("коридор").on(level=254)
}
```

**Ночной свет по датчику или кнопке, с предупреждением перед выключением:**

```
def "ночной контур" {
  scene(13).recall(group("ночь"))         # 30/254 и 2200 K одним кадром
  timer("ночь-выкл").cancel()
}

rule "ночь: вход" {
  when input(dev=5, inst=0) becomes occupied
  when input(dev=3, inst=0) is short_press
  if   time in 23:00 .. sunrise
  do   call("ночной контур")
}

rule "ночь: погашение" {
  when input(dev=5, inst=0) becomes vacant
  if   time in 23:00 .. sunrise
  do   group("ночь").level(10)   # притухли: «сейчас выключусь»
       timer("ночь-выкл").start(30s)
}

rule "ночь: выключение" {
  when timer("ночь-выкл") fires
  do   group("ночь").off()
       hcl.resume(group("ночь"))
}
```

**Ночь по таблице комнат** — когда лёг весь дом, в коридоре остаётся ночной свет, а утром он
гаснет ([`night.md`](night.md)):

```
rule "ночник: зажечь" {
  when night starts
  do   room("коридор").on()
}

rule "ночник: погасить" {
  when night ends
  do   room("коридор").off()
}
```

**Сценная панель с индикацией** (радиокнопки, `instanceGroup1 = 4` у набора):

```
rule "зал: сцены с панели" {
  when input(group=4, type=button) is short_press
  do   scene(event.option).recall(group("зал"))
       panel_select(group=4, selected=event.option)
}

rule "зал: вернуть индикацию" {
  when input device(dev=3) power cycled
  do   panel_select(group=4, selected=var("зал-сцена"))
}
```

**«Ушёл»** — гасим всё, через 5 минут отдаём управление расписанию:

```
rule "ушёл" {
  when input(dev=3, inst=2) is long_press_start
  do   broadcast.off()
       var("режим").set("нет дома")
       mqtt.publish("dali2rust/mode", "away", retain=true)
       after 5m do { hcl.resume(broadcast) }
}
```

**Восстановление режима после перезагрузки:**

```
rule "boot: режим по умолчанию" {
  when controller starts
  when controller becomes active
  do   var("режим").set("обычный")
       panel_select(group=4, selected=1)
}
```
