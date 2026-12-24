@stage-R18
Feature: Redundancy — work that is under way when the bus changes hands

  Two controllers and a real button with a knob on one simulated line. The
  primary dies in the middle of something a person or the controller had
  started; what is left of it, and what the standby makes of it, is the subject.
  The push of the knob is key 2 of the settings and contact 3 of the board.

  Background:
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 2
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And I give the "short_press" of key 2 of button 5 the action {"kind":"on","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":100}
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers

  @id:RED-070
  Scenario: A knob goes on through a takeover from the level it had reached, and a primary that returns loses at most its first click
    When I give the "turn" of key 1 of button 5 the action {"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}
    Then the standby should eventually hold the configuration of this controller
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    When a person turns the knob of button 5 by 5 detents clockwise within 200 ms
    Then lamps 20 and 21 on this bus reach level 140
    When this controller loses power
    Then the standby should eventually be active
    When a person turns the knob of button 5 by 3 detents clockwise within 200 ms
    Then lamps 20 and 21 on this bus reach level 164
    When this controller is switched on again
    Then the standby should eventually be passive
    When a person turns the knob of button 5 by 3 detents counter-clockwise within 200 ms
    Then lamps 20 and 21 on this bus reach level 148

  @id:RED-071
  Scenario: Two quick presses do their one action whether a controller answers, nobody does or the standby does
    When I give the "double_press" of key 2 of button 5 the action {"kind":"on","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":50}
    Then the standby should eventually hold the configuration of this controller
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":4000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When a person presses key 3 of button 5 twice 250 ms apart
    Then lamps 20 and 21 on this bus reach level 50
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    When this controller loses power
    And a person presses key 3 of button 5 twice 250 ms apart
    Then lamps 20 and 21 on this bus reach level 50
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":400} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the standby should eventually be active
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    When a person presses key 3 of button 5 twice 250 ms apart
    Then lamps 20 and 21 on this bus reach level 50

  @id:RED-072
  Scenario: The light a key lit for a time goes out by the standby when the primary died before it
    When I give the "short_press" of key 2 of button 5 the action {"kind":"on_then_off","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":90,"seconds":8}
    Then the standby should eventually hold the configuration of this controller
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 90
    When this controller loses power
    Then the standby should eventually be active
    And lamps 20 and 21 on this bus turn off

  @id:RED-073
  Scenario: An operation the primary had answered 202 is unknown to the standby, and the same work asked there is done
    When I PATCH JSON {"rows":[{"virtual_lamp_id":1,"desired":[false,false,false,false,true,false,false,false,false,false,false,false,false,false,false,false]}]} to "/api/v1/adapters/0/group-membership-matrix"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the standby should eventually hold the configuration of this controller
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the response status should be 202
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    Then the last operation is unknown here
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":77} to "/api/v1/adapters/0/groups/4/target-state"
    Then the response status should be 202
    And lamp 20 on this bus reaches level 77

  @id:RED-074
  Scenario: Rules and a button replaced while the standby held the bus are still there after the primary returns
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I replace the rules with "when input(dev=5, inst=1) is double_press do group(3).level(33)"
    And the button at address 5 burns out
    And a new button without an address is wired to this bus
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/scan"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {"new_short_address":0} to "/api/v1/adapters/0/input-devices/5/button/replace"
    Then the last operation eventually succeeds within the full-segment budget
    When this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication
    When I turn to this controller
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "DB4BB76875C50EF7"
    And the JSON pointer "/source" at "/api/v1/rules" should eventually contain "level(33)"
    And the standby should eventually hold the configuration of this controller

  @id:RED-075
  Scenario: A schedule goes on from the standby and drives the lamps it finds dark
    Given the clocks of the pair read 600 minutes past midnight
    When I POST JSON {"schedule_id":"day","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"group","group_ids":[3]}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"absolute","level":120,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the last operation eventually succeeds
    And lamps 20 and 21 on this bus reach level 120
    And the standby should eventually hold the configuration of this controller
    When this controller loses power
    Then the standby should eventually be active
    And the standby should eventually send the lamp command "86 78"

  @id:RED-076
  Scenario: The next point of a schedule comes from the standby although the points before it came from the primary
    Given the clocks of the pair read 600 minutes past midnight
    When I POST JSON {"schedule_id":"day","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"group","group_ids":[3]}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"absolute","level":120,"color_temperature_kelvin":null},{"time_ref":"absolute","offset_minutes":720,"level_mode":"absolute","level":130,"color_temperature_kelvin":null},{"time_ref":"absolute","offset_minutes":840,"level_mode":"absolute","level":150,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the last operation eventually succeeds
    And lamps 20 and 21 on this bus reach level 120
    And the standby should eventually hold the configuration of this controller
    Given the clocks of the pair read 730 minutes past midnight
    Then lamps 20 and 21 on this bus reach level 130
    When this controller loses power
    Then the standby should eventually be active
    Given the clock of the standby reads 850 minutes past midnight
    Then lamps 20 and 21 on this bus reach level 150

  @id:RED-077
  Scenario: A level set by hand over a schedule stays through a takeover until midnight
    Given the clocks of the pair read 600 minutes past midnight
    When I POST JSON {"schedule_id":"day","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"group","group_ids":[3]}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"absolute","level":120,"color_temperature_kelvin":null},{"time_ref":"absolute","offset_minutes":840,"level_mode":"absolute","level":150,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the last operation eventually succeeds
    And lamps 20 and 21 on this bus reach level 120
    And the standby should eventually hold the configuration of this controller
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    And the schedule "day" of this controller is eventually held by hand
    When the standby is told that something changed
    Then the schedule "day" of the standby is eventually held by hand
    When this controller loses power
    Then the standby should eventually be active
    Given the clock of the standby reads 850 minutes past midnight
    When I turn to the standby
    And the scheduler has run 2 more ticks
    Then lamps 20 and 21 on this bus reach level 100
    Given the clock of the standby reads 1990 minutes past midnight
    Then lamps 20 and 21 on this bus reach level 120

  @id:RED-100
  Scenario: A primary that returns keeps a level set by hand while it was away
    Given the clocks of the pair read 600 minutes past midnight
    When I POST JSON {"schedule_id":"day","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"group","group_ids":[3]}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"absolute","level":120,"color_temperature_kelvin":null},{"time_ref":"absolute","offset_minutes":840,"level_mode":"absolute","level":150,"color_temperature_kelvin":null}]} to "/api/v1/hcl-schedules"
    Then the last operation eventually succeeds
    And lamps 20 and 21 on this bus reach level 120
    And the standby should eventually hold the configuration of this controller
    When this controller loses power
    Then the standby should eventually be active
    And the standby should eventually send the lamp command "86 78"
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    And the schedule "day" of the standby is eventually held by hand
    When this controller is switched on again
    Given the clocks of the pair read 850 minutes past midnight
    Then the standby should eventually be passive
    And the schedule "day" of this controller is eventually held by hand
    When I turn to this controller
    And the scheduler has run 2 more ticks
    Then lamps 20 and 21 on this bus reach level 100
    And the schedule "day" of the standby is eventually held by hand
    Given the clocks of the pair read 1990 minutes past midnight
    Then lamps 20 and 21 on this bus reach level 120

  @id:RED-078
  Scenario: A standby that restarted while it held the bus still hands back what was changed on it
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I name button 5 "Hall" and wait until it is saved
    And the standby loses power
    And the standby is switched on again
    And this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication
    When I turn to this controller
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"

  @id:RED-079
  Scenario: A firmware update cut off by the death of the primary leaves the button working for the standby
    When firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I POST JSON {"adapter_id":0,"short_addresses":[5]} to "/api/v1/button-firmware/updates"
    Then the transfer waits at its page
    When this controller loses power
    And the held transfer goes on
    Then the standby should eventually be active
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    And button 5 on this bus runs firmware "1.0"
    When I turn to the standby
    And I send a GET request to "/api/v1/button-firmware"
    Then the JSON pointer "/package" should be null

  @id:RED-080
  Scenario: Home Assistant finds the same lamps on the standby after a takeover, and only there
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    Then the MQTT broker should eventually hold a subscription to "dali/ctl1/+/vl/+/set"
    And the standby should eventually hold the configuration of this controller
    When I turn to the standby
    Then the MQTT broker should never have received a subscription to "dali/ctl1/+/vl/+/set"
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    Then the MQTT broker should eventually hold a subscription to "dali/ctl1/+/vl/+/set"
    And MQTT should have a retained "online" on "dali/ctl1/availability"
    When Home Assistant publishes {"state":"ON","brightness":90} on "dali/ctl1/a0/vl/1/set"
    Then lamp 20 on this bus reaches level 90
    When this controller is switched on again
    Then the standby should eventually be passive
    When I turn to the standby
    Then the MQTT broker should eventually hold no session
    And MQTT should have a retained "offline" on "dali/ctl1/availability"

  @id:RED-081
  Scenario: A button that only sends events waits for the standby, and its keys work again once the standby leads
    When I choose the mode "events_only" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    And the standby should eventually hold the configuration of this controller
    When this controller loses power
    And a person holds key 3 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 84 02"
    And the standby should eventually be active
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100

  @id:RED-082
  Scenario: A blank board in place of a dead primary takes the whole configuration while it is passive, and then the bus
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I name button 5 "Hall" and wait until it is saved
    And a blank board takes the place of this controller and is told to stay passive in the pair
    Then the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    Then the response status should be 200
    And the standby should eventually be passive
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100

  @id:RED-083
  Scenario: A button that acts itself drives the lamps with a controller, without one and beside the standby, and sends no event
    When I choose the mode "autonomous" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    And the standby should eventually hold the configuration of this controller
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    And the bus heard from the buttons exactly "86 64"
    When this controller loses power
    And a person holds key 3 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "86 64"
    And the standby should eventually be active
    When a person holds key 3 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "86 64"
    And the light of lamps 20 and 21 on this bus stands still

  @id:RED-084
  Scenario: A standby that lost power after it had led, with nothing changed on it, does not bring an older name back
    When this controller loses power
    Then the standby should eventually be active
    When the standby loses power
    And this controller is switched on again
    And I turn to this controller
    And I name button 5 "Kitchen" and wait until it is saved
    And the standby is switched on again
    Then the standby should eventually be passive
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Kitchen"
    And the standby should eventually report "conflicts" as 0 of its replication

  @id:RED-085
  Scenario: A name changed on both controllers stays as the primary has it, and the standby says so
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I name button 5 "Hall" and wait until it is saved
    And the standby loses power
    And this controller is switched on again
    And I turn to this controller
    And I name button 5 "Kitchen" and wait until it is saved
    And the standby is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "conflicts" as 1 of its replication
    And the standby should eventually report "pending" as [] of its replication
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Kitchen"

  @id:RED-086
  Scenario: A primary that does not know its peer's address leaves the change on the standby, which names the reason until it is taken
    When I PATCH JSON {"peer_url":""} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I name button 5 "Hall" and wait until it is saved
    And this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "not_taken" as "peer_without_peer_url" of its replication
    When I turn to the standby
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"
    When this controller learns the address of the standby again
    Then the standby should eventually report "not_taken" as null of its replication
    When I turn to this controller
    Then the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"

  @id:RED-090
  Scenario: A press is done once although the standby took the bus between its event and the button's question
    When I turn to the standby
    And I PATCH JSON {"probe_interval_ms":4000} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When this controller loses power
    And the standby takes the bus between the event of key 3 of button 5 and the question that follows
    Then lamps 20 and 21 on this bus reach level 100
    And the standby has sent the lamp command "86 64" 0 times
