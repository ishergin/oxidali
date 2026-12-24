@stage-R18
Feature: Two controllers and the buttons share one DALI line

  Both controllers are the whole production stack, the buttons run their own
  firmware, and everything meets on one simulated line. Nothing is scripted.

  Background:
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And I give the "short_press" of key 1 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers

  @id:RED-060
  Scenario: A key works before the primary dies, while the standby holds the bus and after the primary returns, once each time
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And this controller has sent the lamp command "86 C8" 1 time
    And the standby has sent the lamp command "86 C8" 0 times
    When this controller loses power
    Then the standby should eventually be active
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn off
    When this controller is switched on again
    Then the standby should eventually be passive
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on

  @id:RED-061
  Scenario: Between the death of the primary and the takeover the button acts itself, and the standby goes on from what it did
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":4000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When this controller loses power
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 87 93, 87 00"
    And lamps 20 and 21 on this bus turn off
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":400} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the standby should eventually be active
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the standby has sent the lamp command "86 C8" 1 time

  @id:RED-062
  Scenario: A held key goes on dimming through a takeover and the light stands still once the key is let go
    When I give the "long_press_start" of key 1 of button 5 the action {"kind":"dim","targets":[{"scope":"group","adapter_id":0,"id":3}]}
    Then the standby should eventually hold the configuration of this controller
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When a person presses key 1 of button 5 and keeps holding it
    And 900 ms pass on this bus
    And this controller loses power
    Then the standby should eventually be active
    When 700 ms pass on this bus
    And the person lets go of button 5
    Then the light of lamps 20 and 21 on this bus stands still

  @id:RED-063
  Scenario: What was changed while the standby held the bus is still there after the primary returns
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds
    When I give the "short_press" of key 2 of button 5 the action {"kind":"on","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":120}
    And I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/input-devices/5"
    Then the response status should be 200
    When this controller is switched on again
    Then the standby should eventually be passive
    When a person holds key 2 of button 5 for 200 ms
    Then this controller has sent the lamp command "86 78" 1 time
    And the standby should eventually hold the configuration of this controller
    And the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"

  @id:RED-064
  Scenario: A line torn between the two controllers leaves each with its own half, and one of them once it is whole
    When this controller is cut off from the DALI line
    Then the standby should eventually be active
    And this controller should eventually be active
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    When this controller is back on the DALI line
    Then the standby should eventually be passive
    When a person holds key 1 of button 5 for 200 ms
    Then this controller has sent the lamp command "86 00" 1 time
    And lamps 20 and 21 on this bus turn off
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on

  @id:RED-065
  Scenario: Without a network the pair keeps its roles and its keys, and the copy catches up once it is back
    When the network goes down
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And this controller has sent the lamp command "86 C8" 1 time
    And the standby has sent the lamp command "86 C8" 0 times
    When the network is back
    Then the standby should eventually be passive
    And this controller should eventually be active
    When the standby leaves the network
    And I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/input-devices/5"
    Then the response status should be 200
    When the standby is back on the network
    Then the standby should eventually hold the configuration of this controller
    When I turn to the standby
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"

  @id:RED-066
  Scenario: The deadline of a rule comes on the standby when the primary died before it
    When I PUT JSON {"base_revision":0,"source":"rule \"short light\" {\n  when input(dev=5, inst=2) is short_press\n  do group(3).on(level=180)\n     wait 6s\n     group(3).off()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    And the standby should eventually hold the configuration of this controller
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When this controller loses power
    Then the standby should eventually be active
    And lamps 20 and 21 on this bus turn off

  @id:RED-067
  Scenario: A key pressed while both controllers hold the bus acts once for the person
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":60000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller is switched on again
    And a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And the standby should eventually be active
    And this controller has sent the lamp command "86 C8" 1 time
    And the standby has sent the lamp command "86 C8" 1 time
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off

  @id:RED-097
  Scenario: A toggle pressed while both controllers hold the bus puts lit lamps out although the primary has not seen them since its start
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":60000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller is switched on again
    And a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    And the light of lamps 20 and 21 on this bus stands still
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on

  @id:RED-098
  Scenario: A returning primary leaves the keys to the standby until the standby has given way
    When I PATCH JSON {"boot_listen_ms":3000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":60000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller is switched on again
    And a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    And the standby has sent the lamp command "86 00" 1 time
    And this controller has sent the lamp command "86 00" 0 times

  @id:RED-099
  Scenario: Every press flips the light once while the primary dies, the standby takes over and the primary returns
    When I PATCH JSON {"boot_listen_ms":1500} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller loses power
    Then each of 6 presses of key 1 of button 5 flips lamps 20 and 21 on this bus
    And the standby should eventually be active
    When this controller is switched on again
    Then each of 8 presses of key 1 of button 5 flips lamps 20 and 21 on this bus
    And the standby should eventually be passive

  @id:RED-068
  Scenario: A line without power moves no role, and the pair works again once it is back
    When this bus loses its power
    And 5000 ms pass on this bus
    Then this controller should eventually be active
    And the standby should eventually be passive
    When this bus has its power again
    And 3000 ms pass on this bus
    Then the standby should eventually be passive
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on

  @id:RED-069
  Scenario: A change made on the passive controller of a pair is refused instead of being lost with the next copy
    When I turn to the standby
    And I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/input-devices/5"
    Then the response status should be 409
    And the JSON field "error" should be "controller_standby"
    When I PATCH JSON {"probe_interval_ms":1000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/input-devices/5"
    Then the response status should be 200
