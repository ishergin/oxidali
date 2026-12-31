@stage-I1
Feature: State-fanout integration for api and sniffer sources

  @id:SYS-210
  Scenario: Group target-state from the api updates applied member lamps
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    And adapter 0 group add for short 0 group 7 is scripted
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds
    Given a DALI mock transport with no response
    When I PUT JSON {"power":"on","level":200} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 202
    And the virtual lamp 1 runtime level should eventually be 200
    And the virtual lamp 1 last_dapc_source should be "group"

  @id:SYS-211
  Scenario: Scene recall from the api updates applied scene rows
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I send a POST request to "/api/v1/adapters/0/scenes/3/apply"
    Then the last operation eventually succeeds
    Given a DALI mock transport with no response
    When I send a POST request to "/api/v1/adapters/0/scenes/3/recall"
    Then the response status should be 200
    And the virtual lamp 1 runtime level should eventually be 100
    And the virtual lamp 1 last_dapc_source should be "scene"

  @id:SYS-241
  Scenario: Group-scoped scene recall from the api projects the member lamp
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    And adapter 0 group add for short 0 group 7 is scripted
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds
    Given adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I send a POST request to "/api/v1/adapters/0/scenes/3/apply"
    Then the last operation eventually succeeds
    Given a DALI mock transport with no response
    When I POST JSON {"scope":"group","group_id":7} to "/api/v1/adapters/0/scenes/3/recall"
    Then the response status should be 200
    And the DALI mock transport should have sent only a group 7 go-to-scene 3 frame
    And the virtual lamp 1 runtime level should eventually be 100
    And the virtual lamp 1 last_dapc_source should be "scene"

  @id:SYS-212
  Scenario: Sniffer-observed short DAPC projects runtime state without product commands
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When a foreign DAPC frame for short address 0 level 180 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 180
    And the virtual lamp 1 last_dapc_source should be "sniffer"
    And the DALI mock transport should have received 0 forward frame

  @id:SYS-246
  Scenario: A foreign arc-power verb is resolved against the registry's own shadow
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When a foreign DAPC frame for short address 0 level 137 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 137
    When a foreign DAPC frame for short address 0 level 0 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 0
    When a foreign go-to-last-active-level for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 137
    And the DALI mock transport should have received 0 forward frame

  @id:SYS-213
  Scenario: Sniffer-observed scene recall projects applied rows
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I send a POST request to "/api/v1/adapters/0/scenes/3/apply"
    Then the last operation eventually succeeds
    Given a DALI mock transport with no response
    When a foreign broadcast recall of scene 3 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 100
    And the virtual lamp 1 last_dapc_source should be "scene"
    And the DALI mock transport should have received 0 forward frame

  @id:SYS-214
  Scenario: Unknown sniffer frames project nothing and never publish product commands
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When an unrecognized foreign frame is observed on the bus
    And a foreign DAPC frame for short address 0 level 90 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 90
    And the DALI mock transport should have received 0 forward frame

  @id:SYS-215
  Scenario: Sniffer-observed DT8 colour writes preserve the shared ColorValue contract
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When a foreign DT8 CCT 4000K write for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 4000K
    And the virtual lamp 1 last_dapc_source should be null
    When a foreign DT8 xy write of 0.2 0.4 for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime xy should eventually be 0.2 0.4
    When a foreign DT8 RGB write of 254 10 20 for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime rgb should eventually be 255 55 79
    And the DALI mock transport should have received 0 forward frame

  @id:SYS-258
  Scenario: A foreign colour activation with some components masked leaves the colour unknown
    Given adapter 0 has a discovered and bound rgbwaf-capable virtual lamp 1 on physical device 0
    When a foreign DT8 RGB write of 254 10 20 for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime rgb should eventually be 255 55 79
    When a foreign DT8 RGB write of 255 255 255 for short address 0 is observed on the bus
    And a foreign DAPC frame for short address 0 level 100 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 100
    And the virtual lamp 1 runtime rgb should eventually be 255 55 79
    When a foreign DT8 RGB write of 254 255 20 for short address 0 is observed on the bus
    And a foreign DAPC frame for short address 0 level 120 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 120
    And the virtual lamp 1 runtime colour should eventually be unknown
    And the DALI mock transport should have received 0 forward frame

  @id:SYS-259
  Scenario: A partly masked foreign colour activation of a group leaves its members' colour unknown
    Given adapter 0 has a discovered and bound rgbwaf-capable virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    And adapter 0 group add for short 0 group 7 is scripted
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds
    When a foreign DT8 RGB write of 254 10 20 for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime rgb should eventually be 255 55 79
    When a foreign DT8 RGB write of 254 255 20 for group 7 is observed on the bus
    Then the virtual lamp 1 runtime colour should eventually be unknown

  @id:SYS-260
  Scenario: A foreign colour temperature from DTRs that a frame the controller could not decode may have changed leaves the colour unknown
    Given adapter 0 has a discovered and bound xy-capable virtual lamp 1 on physical device 0
    When a foreign DT8 CCT 4000K write for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 4000K
    When a frame the controller could not decode is on the bus
    And a foreign DT8 colour temperature write without its DTR frames for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime colour should eventually be unknown

  @id:SYS-261
  Scenario: A DTR frame the controller could not decode is not taken from an earlier write
    Given adapter 0 has a discovered and bound xy-capable virtual lamp 1 on physical device 0
    When a foreign DT8 CCT 4000K write for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 4000K
    When a foreign DT8 CCT 2500K write whose DTR1 frame the controller could not decode for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime colour should eventually be unknown

  @id:SYS-262
  Scenario: A colour temperature write whose DTR the master reads back is still decoded
    Given adapter 0 has a discovered and bound xy-capable virtual lamp 1 on physical device 0
    When a foreign DT8 CCT 2500K write verified by QUERY CONTENT DTR for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 2500K

  @id:SYS-263
  Scenario: A colour temperature nobody can read keeps the colour of a group member without colour temperature
    Given adapter 0 has a discovered and bound virtual lamp 1 with RGBWAF channels only
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    And adapter 0 group add for short 0 group 7 is scripted
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds
    When a foreign DT8 RGB write of 254 10 20 for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime rgb should eventually be 255 55 79
    When a frame the controller could not decode is on the bus
    And a foreign DT8 colour temperature write without its DTR frames for group 7 is observed on the bus
    And a foreign DAPC frame for short address 0 level 100 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 100
    And the virtual lamp 1 runtime rgb should eventually be 255 55 79

  @id:SYS-264
  Scenario: A colour temperature from DTRs written before an unrelated command is the value of those DTRs
    Given adapter 0 has a discovered and bound xy-capable virtual lamp 1 on physical device 0
    When a foreign DT8 CCT 4000K write for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 4000K
    When the foreign DTR frames of a 2500K colour temperature are observed on the bus
    And a foreign DAPC frame for short address 0 level 100 is observed on the bus
    And a foreign DT8 colour temperature write without its DTR frames for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 2500K

  @id:SYS-265
  Scenario: One DTR pair sent to a gear and then to a group sets the colour temperature of the group's members
    Given adapter 0 has a discovered and bound xy-capable virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    And adapter 0 group add for short 0 group 7 is scripted
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds
    When a foreign DT8 CCT 2500K write for short address 5 and then for group 7 from the same DTR frames is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 2500K

  @id:SYS-266
  Scenario: The controller's own DTR frame inside a foreign write is part of the colour temperature the gear takes
    Given adapter 0 has a discovered and bound xy-capable virtual lamp 1 on physical device 0
    And a cct 3000K target-state script for short address 0
    When a foreign DTR0 frame of 250 is observed on the bus
    And I PUT JSON {"color_mode":"cct","color_temperature_kelvin":3000} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors
    When a foreign DTR1 frame of 0 is observed on the bus
    And a foreign DT8 colour temperature write without its DTR frames for short address 0 is observed on the bus
    Then the virtual lamp 1 runtime color temperature should eventually be 12987K

  @id:SYS-217
  Scenario: A sniffer-observed DAPC keeps runtime status it never observed
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds
    Given a golden attribute-read identity script for short address 0
    When I start an attribute read for adapter 0 physical device 0 with memory_banks "identity"
    Then the last operation eventually succeeds
    And adapter 0 physical device 0 eventually exposes the golden runtime status and memory-bank identity
    When a foreign DAPC frame for short address 0 level 180 is observed on the bus
    Then the physical device 0 state level should eventually be 180
    And adapter 0 physical device 0 eventually exposes the golden runtime status and memory-bank identity

  @id:SYS-251
  Scenario: A foreign SET SCENE pair leaves the scene level unread instead of keeping ours
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I send a POST request to "/api/v1/adapters/0/scenes/3/apply"
    Then the last operation eventually succeeds
    And physical device 0 scene 3 level should be 100
    When a foreign SET SCENE 3 pair for short address 0 is observed on the bus
    Then the stats dali foreign_scene_writes_total should eventually be 1
    And physical device 0 scene 3 level should be unread
    And the scene 3 matrix row for virtual lamp 1 should be dirty with nothing applied

  @id:SYS-252
  Scenario: A foreign REMOVE FROM SCENE pair takes the gear out of the scene
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I send a POST request to "/api/v1/adapters/0/scenes/3/apply"
    Then the last operation eventually succeeds
    When a foreign REMOVE FROM SCENE 3 pair for short address 0 is observed on the bus
    Then the stats dali foreign_scene_writes_total should eventually be 1
    And physical device 0 scene 3 level should be 255
    And the scene 3 matrix row for virtual lamp 1 should be dirty with nothing applied

  @id:SYS-253
  Scenario: A SET SCENE pair split by another frame changes nothing
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 scene 3 desired row for virtual lamp 1 has level 100
    And a DALI mock transport with no response
    And adapter 0 scene 3 write for short 0 level 100 is scripted
    When I send a POST request to "/api/v1/adapters/0/scenes/3/apply"
    Then the last operation eventually succeeds
    When a foreign SET SCENE 3 pair for short address 0 split by another frame is observed on the bus
    And a foreign SET SCENE 4 pair for short address 0 is observed on the bus
    Then the stats dali foreign_scene_writes_total should eventually be 1
    And physical device 0 scene 3 level should be 100
    And physical device 0 scene 4 level should be unread

  @id:SYS-272
  Scenario: A foreign UP on a group leaves its lamp lit at a level nobody knows
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    And adapter 0 group add for short 0 group 7 is scripted
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds
    Given a DALI mock transport with no response
    When a foreign DAPC frame for short address 0 level 90 is observed on the bus
    Then the virtual lamp 1 runtime level should eventually be 90
    When a foreign UP for group 7 is observed on the bus
    Then the physical device 0 state level should eventually be null
    And the physical device 0 state power should eventually be "on"

  @id:SYS-273
  Scenario: One command to the whole line is one message to the registry whatever the number of its lamps
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    And I remember the diagnostics projector counter "runtime_updates_published"
    When another master sets the whole line to level 120
    Then virtual lamp 1 should eventually be on at level 120
    And virtual lamp 2 should eventually be on at level 120
    And the diagnostics projector counter "runtime_updates_published" should have grown by 1
