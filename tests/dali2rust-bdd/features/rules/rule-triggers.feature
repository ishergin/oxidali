@stage-I10
Feature: Every trigger of a rule is heard from what happens to the frame it puts on the wire

  A rule answers here with one broadcast STEP UP (address byte FF, opcode 03)
  or STEP DOWN (04), frames nothing else in a scenario sends. Each trigger is
  provoked the way an installation provokes it: an event frame, a lamp's
  state, the clock, the broker, a neighbour's datagram.

  @id:RULE-103
  Scenario Outline: The event an input trigger names starts its rule and the event before it does not
    Given the mock bus answers 24-bit query "0B FE 35" with "01"
    And the mock bus answers 24-bit query "0B 00 80" with "<type>"
    When input devices are scanned on adapter 0 and the scan succeeds
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when <trigger>\n  do broadcast.step_up()\n}\nrule \"witness\" cooldown 0ms {\n  when input(dev=5, inst=0) is any_event\n  do log(\"w\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When a 24-bit input event frame <before> is observed on the bus
    Then the rule "witness" eventually has fired 1 time
    And the rule "r" should have fired 0 times
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame <after> is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

    Examples:
      | type | trigger                                      | before   | after    |
      | 01   | input(dev=5, inst=0) is press                | 0A 80 00 | 0A 80 01 |
      | 01   | input(dev=5, inst=0) is event(data=5)        | 0A 80 02 | 0A 80 05 |
      | 03   | input(dev=5, inst=0) becomes occupied        | 0A 80 04 | 0A 80 02 |
      | 04   | input(dev=5, inst=0).light crosses above 300 | 0A 80 64 | 0A 81 F4 |
      | 04   | input(dev=5, inst=0).light crosses below 300 | 0A 81 F4 | 0A 80 64 |

  @id:RULE-104
  Scenario: A knob that turns starts its rule
    Given the mock bus answers 24-bit query "0B FE 35" with "01"
    And the mock bus answers 24-bit query "0B 00 80" with "02"
    When input devices are scanned on adapter 0 and the scan succeeds
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when input(dev=5, inst=0).position changes\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 64 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-105
  Scenario: An input device that says it lost its power starts its own rule and no other device's
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when input device(dev=5) power cycled\n  do broadcast.step_up()\n}\nrule \"other\" cooldown 0ms {\n  when input device(dev=6) power cycled\n  do broadcast.step_down()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame FE E0 45 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time
    And the rule "other" should have fired 0 times

  @id:RULE-106
  Scenario: A lamp that passes a level, and a lamp that goes dark, start their rules
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When a foreign DAPC frame for short address 0 level 90 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 90
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when lamp(1).level crosses above 100\n  do broadcast.step_up()\n}\nrule \"dark\" cooldown 0ms {\n  when lamp(1) turns off\n  do broadcast.step_down()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When a foreign DAPC frame for short address 0 level 95 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 95
    Given the DALI mock transport trace is cleared
    When a foreign DAPC frame for short address 0 level 120 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "dark" should have fired 0 times
    When a foreign DAPC frame for short address 0 level 0 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF04
    And the rule "r" should have fired 1 time

  @id:RULE-107
  Scenario: A group whose first lamp comes on starts its rule
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And physical device 0 reports membership of group 7 read from the gear
    When a foreign DAPC frame for short address 0 level 0 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 0
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when group(7) becomes any_on\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When a foreign DAPC frame for short address 0 level 120 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-108
  Scenario: A scene another master recalls starts its rule
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when scene(3) recalled\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-109
  Scenario: Gear not heard since the start comes online with its first answer
    Given in-memory slice persistence is enabled for the host stack
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when device(0) comes online\n  do broadcast.step_up()\n}\nrule \"tick\" cooldown 0ms {\n  when every 1s\n  do log(\"t\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I restart the host stack
    Then the rule "tick" eventually has fired at least 2 times
    And the rule "r" should have fired 0 times
    When a foreign DAPC frame for short address 0 level 120 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-110
  Scenario: A schedule one rule holds and another lets go starts the rules that watch it
    Given the controller clock reads 600 minutes past midnight
    When I POST JSON {"schedule_id":"day","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"group","group_ids":[4]}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"absolute","level":100,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the scheduler should drive group 4 to level 100
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when hcl override starts for group(4)\n  do broadcast.step_up()\n}\nrule \"clear\" cooldown 0ms {\n  when hcl override clears for group(4)\n  do broadcast.step_down()\n}\nrule \"hold\" cooldown 0ms {\n  when http trigger\n  do hcl.hold(group(4))\n}\nrule \"resume\" cooldown 0ms {\n  when http trigger\n  do hcl.resume(group(4))\n}\nrule \"tick\" cooldown 0ms {\n  when every 1s\n  do log(\"t\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rule "tick" eventually has fired at least 2 times
    When I POST JSON {} to "/api/v1/rules/hold/run"
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "clear" should have fired 0 times
    When I POST JSON {} to "/api/v1/rules/resume/run"
    Then the DALI mock transport should eventually have sent forward frame 0xFF04
    And the rule "r" should have fired 1 time

  @id:RULE-140
  Scenario: A schedule deleted while a rule held its group lets the group go
    Given the controller clock reads 600 minutes past midnight
    When I POST JSON {"schedule_id":"day","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"group","group_ids":[4]}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"absolute","level":100,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the scheduler should drive group 4 to level 100
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when hcl override starts for group(4)\n  do broadcast.step_up()\n}\nrule \"clear\" cooldown 0ms {\n  when hcl override clears for group(4)\n  do broadcast.step_down()\n}\nrule \"hold\" cooldown 0ms {\n  when http trigger\n  do hcl.hold(group(4))\n}\nrule \"tick\" cooldown 0ms {\n  when every 1s\n  do log(\"t\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rule "tick" eventually has fired at least 2 times
    When I POST JSON {} to "/api/v1/rules/hold/run"
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "clear" should have fired 0 times
    When I send a DELETE request to "/api/v1/hcl-schedules/day"
    Then the response status should be 204
    And the DALI mock transport should eventually have sent forward frame 0xFF04

  @id:RULE-111
  Scenario: A document kept through a restart hears the controller start
    Given in-memory slice persistence is enabled for the host stack
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when controller starts\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rule "r" should have fired 0 times
    When I restart the host stack
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-112
  Scenario: A controller switched back to active starts its rule, and one switched off does not
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when controller becomes active\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PATCH JSON {"application_active":false} to "/api/v1/settings/dali"
    Then the response status should be 200
    And the rule "r" should have fired 0 times
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    Then the response status should be 200
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-138
  Scenario: A standby that takes the bus runs its rule as the active controller
    Given this controller has stood down
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when controller becomes active\n  if controller is active\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rule "r" should have fired 0 times
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0,"probe_interval_ms":250,"takeover_after_missed":1} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-113
  Scenario: A timer that runs out starts its rule, and a cancelled one does not
    When I PUT JSON {"base_revision":0,"source":"rule \"arm\" cooldown 0ms {\n  when http trigger\n  do timer(\"soon\").start(1s)\n}\nrule \"disarm\" cooldown 0ms {\n  when http trigger\n  do timer(\"soon\").cancel()\n     timer(\"mark\").start(1s)\n}\nrule \"mark\" cooldown 0ms {\n  when timer(\"mark\") fires\n  do log(\"m\")\n}\nrule \"r\" cooldown 0ms {\n  when timer(\"soon\") fires\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/arm/run"
    When I POST JSON {} to "/api/v1/rules/disarm/run"
    Then the rule "mark" eventually has fired 1 time
    And the rule "r" should have fired 0 times
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/arm/run"
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-114
  Scenario: A period, an hour of the clock and a sunset start their rules
    When I POST JSON {"schedule_id":"where","enabled":false,"algorithm":"stepped","active_days":["mon"],"location":{"latitude_deg":0.0,"longitude_deg":0.0},"targets":[{"adapter_id":0,"scope":"group","group_ids":[9]}],"points":[{"time_ref":"sunset","offset_minutes":0,"level_mode":"absolute","level":60,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the controller clock reads 599 minutes past midnight
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when at 10:00\n  do broadcast.step_up()\n}\nrule \"sun\" cooldown 0ms {\n  when at sunset\n  do broadcast.step_down()\n}\nrule \"then\" cooldown 0ms {\n  when at 17:40\n  do log(\"t\")\n}\nrule \"period\" cooldown 0ms {\n  when every 1s\n  do broadcast.on_and_step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rule "period" eventually has fired at least 2 times
    And the DALI mock transport should eventually have sent forward frame 0xFF08
    And the rule "r" should have fired 0 times
    Given the controller clock reads 600 minutes past midnight
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time
    And the rule "sun" should have fired 0 times
    Given the controller clock reads 1060 minutes past midnight
    Then the rule "then" eventually has fired 1 time
    And the rule "sun" should have fired 0 times
    Given the controller clock reads 1105 minutes past midnight
    Then the DALI mock transport should eventually have sent forward frame 0xFF04
    And the rule "sun" should have fired 1 time
    And the rule "r" should have fired 1 time

  @id:RULE-115
  Scenario: A rule that watches another starts when the other fails
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when rule(\"broken\") fails\n  do broadcast.step_up()\n}\nrule \"broken\" cooldown 0ms {\n  when http trigger\n  do lamp(1).level(+10)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/broken/run"
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-116
  Scenario: A message of the broker starts its rule
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when mqtt \"home/scene\" is \"evening\"\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the MQTT broker should eventually hold a subscription to "home/scene"
    Given the DALI mock transport trace is cleared
    When a broker client publishes "evening" on "home/scene"
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-117
  Scenario: A neighbour's lamp that turns on, and one that passes a level, start their rules
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when cluster.lamp(1, 1) turns on\n  do broadcast.step_up()\n}\nrule \"level\" cooldown 0ms {\n  when cluster.lamp(1, 1).level crosses above 100\n  do broadcast.step_down()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the JSON pointer "/state/power" at "/api/v1/cluster/nodes/1/lamps/1" should eventually be "off"
    And the JSON pointer "/rules/rules/0/runtime/fire_count" at "/api/v1/rules?format=json" should stay "0" for 1000 ms
    When the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 2 as the last page with [{"lamp":1,"power":"on","level":90}]
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "level" should have fired 0 times
    When the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 3 as the last page with [{"lamp":1,"power":"on","level":180}]
    Then the DALI mock transport should eventually have sent forward frame 0xFF04
    And the rule "r" should have fired 1 time

  @id:RULE-118
  Scenario: A channel whose lamps go out starts its rule
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"},{"channel_part":[0,5],"record":16,"mark":[1,5],"send":true,"accept":true}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"part":5,"channel":16,"mark":[1,5],"commanded":true,"lit":1,"known":2,"members":2}]
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/16" should eventually be "true"
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when cluster.channel(16) becomes all_off\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 2 as the last page with [{"part":5,"channel":16,"mark":[1,5],"commanded":false,"lit":0,"known":2,"members":2}]
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-119
  Scenario: A cluster scene a neighbour recalls starts its rule
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"scene":17,"mark":[1,6],"name":"Evening"}]
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when cluster.scene(17) recalled\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When the board "02:00:00:0a:0b:02" sends the command {"scene":[17,1,6]} twice with one sequence number
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-120
  Scenario Outline: The event a neighbour's input trigger names starts its rule and the event before it does not
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when <trigger>\n  do broadcast.step_up()\n}\nrule \"witness\" cooldown 0ms {\n  when cluster.input(1, 5, 0) is any_event\n  do log(\"w\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":5,"instance":0,"instance_type":<type>,"groups":[null,null,null],"scheme":2,"kind":"<kind>","event_info":<before>,"value":<before>} twice with one sequence number
    Then the rule "witness" eventually has fired 1 time
    And the rule "r" should have fired 0 times
    Given the DALI mock transport trace is cleared
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":5,"instance":0,"instance_type":<type>,"groups":[null,null,null],"scheme":2,"kind":"<kind>","event_info":<after>,"value":<after>} twice with one sequence number
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

    Examples:
      | type | kind        | trigger                                        | before | after |
      | 1    | button      | cluster.input(1, 5, 0) is press                | 0      | 1     |
      | 3    | occupancy   | cluster.input(1, 5, 0) becomes occupied        | 4      | 2     |
      | 4    | illuminance | cluster.input(1, 5, 0).light crosses above 300 | 100    | 500   |

  @id:RULE-121
  Scenario: A neighbour's knob that turns starts its rule
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when cluster.input(1, 5, 0).position changes\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":5,"instance":0,"instance_type":2,"groups":[null,null,null],"scheme":2,"kind":"position","event_info":100,"value":100} twice with one sequence number
    Then the DALI mock transport should eventually have sent forward frame 0xFF03
    And the rule "r" should have fired 1 time

  @id:RULE-137
  Scenario: One command to the whole line starts the rule of every lamp it changed and a rule of their group once
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    And physical device 0 reports membership of group 7 read from the gear
    And physical device 1 reports membership of group 7 read from the gear
    When another master darkens the whole line, lamps 1 to 2 on it
    And I PUT JSON {"base_revision":0,"source":"rule \"first\" cooldown 0ms {\n  when lamp(1) turns on\n  do log(\"1\")\n}\nrule \"second\" cooldown 0ms {\n  when lamp(2) turns on\n  do log(\"2\")\n}\nrule \"group\" cooldown 0ms {\n  when group(7) becomes any_on\n  do log(\"g\")\n}\nrule \"dark\" cooldown 0ms {\n  when group(7) becomes all_off\n  do log(\"d\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When another master sets the whole line to level 120
    Then the rule "second" eventually has fired at least 1 times
    And the rule "dark" should have fired 0 times
    When another master darkens the whole line, lamps 1 to 2 on it
    Then the rule "dark" eventually has fired at least 1 times
    And the rule "first" should have fired 1 time
    And the rule "second" should have fired 1 time
    And the rule "group" should have fired 1 time
    And the rule "dark" should have fired 1 time
