@stage-I10
Feature: Every verb of a rule reaches the wire as its own frames

  A rule is run over HTTP and the whole forward trace is the contract: the
  address byte, the opcode and the order (IEC 62386-102 Tables 15 and 16,
  -209 Table 11, -103 Table 21).

  @id:RULE-122
  Scenario Outline: A verb on the whole line is these frames
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when http trigger\n  do <verb>\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the DALI mock transport forward trace should eventually be exactly "<trace>"

    Examples:
      | verb                            | trace |
      | broadcast.on()                  | FF0A |
      | broadcast.on(level=200)         | FEC8 |
      | broadcast.off()                 | FE00 |
      | broadcast.toggle()              | FF0A |
      | broadcast.level(120)            | FE78 |
      | broadcast.dim_up()              | FF01 |
      | broadcast.dim_down()            | FF02 |
      | broadcast.dim_alternate()       | FF08 |
      | broadcast.last_active()         | FF0A |
      | broadcast.stop_fade()           | FEFF |
      | broadcast.recall_max()          | FF05 |
      | broadcast.recall_min()          | FF06 |
      | broadcast.step_up()             | FF03 |
      | broadcast.step_down()           | FF04 |
      | broadcast.on_and_step_up()      | FF08 |
      | broadcast.step_down_and_off()   | FF07 |
      | broadcast.cct(2700)             | A372, C301, C108, FFE7, C108, FFE2 |
      | broadcast.xy(0.313, 0.329)      | A320, C350, C108, FFE0, A339, C354, C108, FFE1, C108, FFE2 |
      | broadcast.rgb(255, 0, 0)        | A3FE, C300, C500, C108, FFEB, A300, C300, C500, C108, FFEC, C108, FFE2 |
      | scene(3).recall()               | FF13 |
      | scene(3).recall(group(4))       | 8913 |
      | scene.cycle(5, 6)               | FF15 |

  @id:RULE-123
  Scenario Outline: A verb that starts from the lamp's own level is this frame and the lamp's read-back
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When a foreign DAPC frame for short address 0 level 90 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 90
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when http trigger\n  do <verb>\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the DALI mock transport should eventually have sent forward frame 0x<frame>
    And the rule "r" eventually has fired 1 time
    And the rule "r" should have the last outcome "ok"

    Examples:
      | verb                                  | frame |
      | lamp(1).level(+10)                    | 0064 |
      | lamp(1).level(-10)                    | 0050 |
      | lamp(1).dim(+10)                      | 0064 |
      | lamp(1).dim(-10)                      | 0050 |
      | lamp(1).toggle()                      | 0000 |
      | broadcast.level(lamp(1).level + 5)    | FE5F |

  @id:RULE-124
  Scenario: A rule writes the scene of its lamps into the gear
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when http trigger\n  do scene(3).apply()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the scripted DALI exchanges should eventually be consumed

  @id:RULE-125
  Scenario: A panel's indicators are lit, put out and chosen by a rule
    Given the mock bus answers 24-bit query "0B FE 35" with "02"
    And the mock bus answers 24-bit query "0B 00 80" with "01"
    And the mock bus answers 24-bit query "0B 01 80" with "01"
    When input devices are scanned on adapter 0 and the scan succeeds
    When I PUT JSON {"base_revision":0,"source":"rule \"on\" cooldown 0ms {\n  when http trigger\n  do input(5, 0).feedback.on()\n}\nrule \"off\" cooldown 0ms {\n  when http trigger\n  do input(5, 0).feedback.off()\n}\nrule \"select\" cooldown 0ms {\n  when http trigger\n  do panel_select(group=4, selected=1)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the mock transport 24-bit trace is cleared
    When I POST JSON {} to "/api/v1/rules/on/run"
    Then the mock transport 24-bit trace should eventually be exactly "0B 20 10"
    Given the mock transport 24-bit trace is cleared
    When I POST JSON {} to "/api/v1/rules/off/run"
    Then the mock transport 24-bit trace should eventually be exactly "0B 20 11"
    Given the mock transport 24-bit trace is cleared
    When I POST JSON {} to "/api/v1/rules/select/run"
    Then the mock transport 24-bit trace should eventually be exactly "FF A4 21"

  @id:RULE-126
  Scenario: A wait holds the next verb back and an after lets it pass
    When I PUT JSON {"base_revision":0,"source":"rule \"held\" cooldown 0ms {\n  when http trigger\n  do broadcast.step_up()\n     wait 1s\n     broadcast.step_down()\n}\nrule \"later\" cooldown 0ms {\n  when http trigger\n  do after 1s do { broadcast.step_down() }\n     broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/held/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF03, FF04"
    And forward frames 0 and 1 should be at least 900 milliseconds apart
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/later/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF03, FF04"
    And forward frames 0 and 1 should be at least 900 milliseconds apart

  @id:RULE-127
  Scenario: A block is run in its place and a repeat as many times as it says
    When I PUT JSON {"base_revision":0,"source":"def \"pair\" {\n  broadcast.step_up()\n  broadcast.step_down()\n}\nrule \"r\" cooldown 0ms {\n  when http trigger\n  do repeat 2 { call(\"pair\") }\n     broadcast.recall_max()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF03, FF04, FF03, FF04, FF05"

  @id:RULE-128
  Scenario: A variable one rule sets and adds to chooses the branch of another
    When I PUT JSON {"base_revision":0,"source":"rule \"count\" cooldown 0ms {\n  when http trigger\n  do var(\"n\").set(1)\n     var(\"n\").add(1)\n}\nrule \"r\" cooldown 0ms {\n  when http trigger\n  do if var(\"n\") == 2 { broadcast.step_up() } else { broadcast.step_down() }\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF04"
    When I POST JSON {} to "/api/v1/rules/count/run"
    Then the rule "count" eventually has fired 1 time
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF03"

  @id:RULE-129
  Scenario: A rule switches another one off and on again
    When I PUT JSON {"base_revision":0,"source":"rule \"off\" cooldown 0ms {\n  when http trigger\n  do rule(\"r\").disable()\n}\nrule \"on\" cooldown 0ms {\n  when http trigger\n  do rule(\"r\").enable()\n}\nrule \"r\" cooldown 0ms {\n  when http trigger\n  do broadcast.step_up()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/off/run"
    Then the rule "off" eventually has fired 1 time
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the last operation eventually fails
    And the operation error message should be "rule_disabled"
    And the rule "r" should have fired 0 times
    When I POST JSON {} to "/api/v1/rules/on/run"
    Then the rule "on" eventually has fired 1 time
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF03"

  @id:RULE-130
  Scenario: A timer started again runs from the start and one started twice keeps its end
    When I PUT JSON {"base_revision":0,"source":"rule \"again\" cooldown 0ms {\n  when http trigger\n  do timer(\"t\").start(1h)\n     timer(\"t\").restart(1s)\n}\nrule \"twice\" cooldown 0ms {\n  when http trigger\n  do timer(\"u\").start(1s)\n     timer(\"u\").start(1h)\n}\nrule \"r\" cooldown 0ms {\n  when timer(\"t\") fires\n  do broadcast.step_up()\n}\nrule \"u\" cooldown 0ms {\n  when timer(\"u\") fires\n  do broadcast.step_down()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/again/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF03"
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/twice/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF04"

  @id:RULE-131
  Scenario: A rule publishes to the broker
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" cooldown 0ms {\n  when http trigger\n  do mqtt.publish(\"home/mode\", \"away\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/r/run"
    Then MQTT should have exactly 1 publish on "home/mode"
    And the last MQTT publish on "home/mode" should carry "away"

  @id:RULE-132
  Scenario: Two rules that answer each other with scenes stop at the chain depth
    When I PUT JSON {"base_revision":0,"source":"rule \"start\" cooldown 0ms {\n  when http trigger\n  do scene(3).recall()\n}\nrule \"there\" cooldown 0ms {\n  when scene(3) recalled\n  do scene(4).recall()\n}\nrule \"back\" cooldown 0ms {\n  when scene(4) recalled\n  do scene(3).recall()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/start/run"
    Then the DALI mock transport forward trace should eventually be exactly "FF13, FF14, FF13, FF14, FF13"

  @id:RULE-133
  Scenario: A panel that recalls the same scene again and again is answered every time
    When I PUT JSON {"base_revision":0,"source":"rule \"panel\" cooldown 0ms {\n  when scene(3) recalled\n  do scene(9).recall()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19"
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19, FF19"
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19, FF19, FF19"
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19, FF19, FF19, FF19"
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19, FF19, FF19, FF19, FF19"
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19, FF19, FF19, FF19, FF19, FF19"
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "FF19, FF19, FF19, FF19, FF19, FF19, FF19"

  @id:RULE-134
  Scenario: A lamp another master lights back each time is left to it after the twentieth round
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    When I PUT JSON {"base_revision":0,"source":"rule \"dark\" cooldown 0ms {\n  when lamp(1) turns on\n  do lamp(1).off()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When another master lights short address 0 again each time lamp 1 is put out, until nobody puts it out
    Then the DALI mock transport should have sent only 0000, 21 times
    And the stats pointer "/rules/chain_depth_exceeded" eventually reads 1

  @id:RULE-135
  Scenario Outline: One command that lights eight lamps lets each of them recall its own scene
    Given eight lamps are members of group 1 on the gear
    When the rules light group 1 on <trigger> and each of the eight lamps recalls its own scene
    And another master darkens the whole line, lamps 0 to 7 on it
    Given the DALI mock transport trace is cleared
    When <cause>
    Then each of the eight scenes is eventually recalled once and no chain is cut

    Examples:
      | trigger                           | cause                                                      |
      | input(dev=3, inst=0) is any_event | a 24-bit input event frame 06 80 01 is observed on the bus |
      | http trigger                      | I POST JSON {} to "/api/v1/rules/key/run"                  |

  @id:RULE-136
  Scenario: Two rules that switch the whole line against each other stop at the chain depth
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    When I PUT JSON {"base_revision":0,"source":"rule \"dark\" cooldown 0ms {\n  when lamp(1) turns on\n  do broadcast.off()\n}\nrule \"light\" cooldown 0ms {\n  when lamp(1) turns off\n  do broadcast.on(level=100)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When another master darkens the whole line, lamps 1 to 2 on it
    Given the DALI mock transport trace is cleared
    When another master sets the whole line to level 200
    Then the DALI mock transport forward trace should eventually be exactly "FE00, FE64, FE00, FE64, FE00"
    And the stats pointer "/rules/chain_depth_exceeded" eventually reads 1
