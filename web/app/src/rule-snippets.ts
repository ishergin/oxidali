export interface Snippet {
  label: string
  code: string
}

export const SNIPPETS: readonly Snippet[] = [
  {
    label: 'toggle button',
    code: `rule "corridor: on/off" {
  when input(dev=3, inst=0) is short_press
  do   lamp("corridor").toggle()
}

rule "corridor: dimming" {
  when input(dev=3, inst=0) is long_press_repeat
  do   lamp("corridor").dim_up()           # one UP at each repeat
}

rule "corridor: full light" {
  when input(dev=3, inst=0) is double_press
  do   lamp("corridor").on(level=254)
}`,
  },
  {
    label: 'night light',
    code: `def "night path" {
  scene(13).recall(group("night"))         # 30/254 and 2200 K in one frame
  timer("night-off").cancel()
}

rule "night: entry" {
  when input(dev=5, inst=0) becomes occupied
  when input(dev=3, inst=0) is short_press
  if   time in 23:00 .. sunrise
  do   call("night path")
}

rule "night: going down" {
  when input(dev=5, inst=0) becomes vacant
  if   time in 23:00 .. sunrise
  do   group("night").level(10)   # dim first: "about to go off"
       timer("night-off").start(30s)
}

rule "night: off" {
  when timer("night-off") fires
  do   group("night").off()
       hcl.resume(group("night"))
}`,
  },
  {
    label: 'staircase timer',
    code: `rule "stairs: light by key" {
  when input(dev=3, inst=0) is short_press
  do   lamp("stairs").on(level=200)
       timer("stairs-off").restart(2m)   # another press makes it longer
}

rule "stairs: off by itself" {
  when timer("stairs-off") fires
  do   lamp("stairs").off()
}`,
  },
  {
    label: 'away',
    code: `rule "away" {
  when input(dev=3, inst=2) is long_press_start
  do   broadcast.off()
       var("mode").set("away")
       mqtt.publish("dali2rust/mode", "away", retain=true)
       after 5m do { hcl.resume(broadcast) }
}`,
  },
  {
    label: 'scene panel + LEDs',
    code: `rule "hall: scenes from the panel" {
  when input(group=4, type=button) is short_press
  do   scene(event.option).recall(group("hall"))
       panel_select(group=4, selected=event.option)
}

rule "hall: restore the LEDs" {
  when input device(dev=3) power cycled
  do   panel_select(group=4, selected=var("hall-scene"))
}`,
  },
  {
    label: 'LED follows a group',
    code: `rule "LED: light is on" {
  when group("kitchen") becomes any_on
  do   input(dev=3, inst=0).feedback.on()
}

rule "LED: light is off" {
  when group("kitchen") becomes all_off
  do   input(dev=3, inst=0).feedback.off()
}`,
  },
]
