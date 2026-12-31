@stage-R20
Feature: Rooms — what the button holds for the time no controller answers

  The button itself gives its room the usual column, all lamps at once. It
  holds a copy of the levels: a change of the table leaves the copy as it was,
  the controller names the keys whose copy is older, and the operator has it
  written by saving the key.

  @id:ROOM-140
  Scenario: Without a controller the button lights its room as usual and puts it out, all lamps at once
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | -     |
    And key 1 leads room 1: toggle
    Then room 1 should be led by
      | key | gesture     | verb   | button  |
      | 1   | short_press | toggle | current |
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 29 A0, 28 64, 2A 50"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 29 A0, 2B 00, 29 00"

  @id:ROOM-290
  Scenario: Without a controller a light that goes by HCL comes on at the number of its own row
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And it is 18:05 on a Wednesday
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | yes |
      | lamp 2 | 80    | 3     | -   |
    And schedule "evening" leads group 3 by
      | at    | level |
      | 18:00 | 150   |
    And key 1 leads room 1: toggle
    Then room 1 should be led by
      | key | gesture     | verb   | button  |
      | 1   | short_press | toggle | current |
    And the lights of room 1 should hear from the schedules
      | light  | hears       |
      | lamp 1 | evening 150 |
      | lamp 2 | evening 150 |
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 29 A0, 28 64, 2A 50"

  @id:ROOM-141
  Scenario: Without a controller a key that only lights and a key that only puts out do just that
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | -     | 3     |
    And key 1 leads room 1: on
    And key 2 leads room 1: off
    And the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 28 64"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 28 64"
    When a person holds key 2 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 84 02, BF FE 3D, BF FE 3D, 2B 00, 29 00"
    When a person holds key 2 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 84 02, BF FE 3D, BF FE 3D, 2B 00, 29 00"

  @id:ROOM-142
  Scenario: Without a controller a held key makes the room brighter or dimmer, and lights a dark one
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: dim_up
    And key 2 leads room 1: dim_down
    And the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 2000 ms
    Then the bus heard from the buttons "0A 80 09, BF FE 3D, BF FE 3D, 29 A0, 29 08, 0A 80 0B, 2B 08" first and "2B 01" 3 times or more
    When a person holds key 2 of button 5 for 2000 ms
    Then the bus heard from the buttons "0A 84 09, BF FE 3D, BF FE 3D, 29 02, 2B 02" first and "2B 02" 3 times or more

  @id:ROOM-143
  Scenario: A changed table names the keys whose button holds older levels and writes nothing to the button
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: toggle
    And key 2 leads room 2: on
    And I note what button 5 has written
    And room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 200   | 3     |
    Then the answer should say {"keys":[{"adapter_id":0,"short_address":5,"instance":0,"gesture":"short_press","verb":"toggle","button_copy":"older"}]}
    And room 2 should be led by
      | key | gesture     | verb | button  |
      | 2   | short_press | on   | current |
    And the JSON pointer "/without_controller/outdated" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    And button 5 should write nothing more
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 29 A0, 28 64"

  @id:ROOM-144
  Scenario: A key saved again takes the new levels to its button
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 200   | 3     |
    And key 1 leads room 1: toggle
    Then room 1 should eventually be led by
      | key | gesture     | verb   | button  |
      | 1   | short_press | toggle | current |
    And the JSON pointer "/without_controller/outdated" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "false"
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 29 A0, 28 C8"

  @id:ROOM-145
  Scenario: A change the button has no part in leaves its copy as good as it was
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | -     |
      | lamp 2 | 80    | 3     | -     |
    And key 1 leads room 1: toggle
    And room 1 is now lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 9     | 5000  |
      | lamp 2 | 80    | -     | -     |
    Then room 1 should be led by
      | key | gesture     | verb   | button  |
      | 1   | short_press | toggle | current |

  @id:ROOM-146
  Scenario: A room that lights nothing as usual any more leaves its keys something to write, and the button then does nothing
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | -     | 3     |
    Then room 1 should be led by
      | key | gesture     | verb   | button |
      | 1   | short_press | toggle | older  |
    When key 1 leads room 1: toggle
    Then room 1 should eventually be led by
      | key | gesture     | verb   | button |
      | 1   | short_press | toggle | -      |
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the buttons sent no lamp command

  @id:ROOM-149
  Scenario: A room that lights its lamps again tells of a button that holds nothing yet
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | -     | 3     |
    And key 1 leads room 1: toggle
    Then room 1 should eventually be led by
      | key | gesture     | verb   | button |
      | 1   | short_press | toggle | -      |
    When room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 90    | 3     |
    Then room 1 should be led by
      | key | gesture     | verb   | button  |
      | 1   | short_press | toggle | missing |
    When I delete room 1
    Then the answer should name the keys
      | key | gesture     | verb   | button |
      | 1   | short_press | toggle | -      |

  @id:ROOM-150
  Scenario: A button that acts by itself waits for no table, and a deleted room says that it still lights it
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: on
    And key 2 leads room 1: off
    And I choose the mode "autonomous" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 200   | 3     |
    Then room 1 should be led by
      | key | gesture     | verb | button |
      | 1   | short_press | on   | -      |
      | 2   | short_press | off  | -      |
    When I delete room 1
    Then the answer should name the keys
      | key | gesture     | verb | button |
      | 1   | short_press | on   | older  |
      | 2   | short_press | off  | older  |
    When I PUT JSON {"action":null,"without_controller":{"same":true}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When a person holds key 1 of button 5 for 200 ms
    Then the buttons sent no lamp command
    When I PUT JSON {"action":null,"without_controller":{"same":true}} to "/api/v1/adapters/0/input-devices/5/keys/1/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "no_own_action"

  @id:ROOM-151
  Scenario: A key of the whole house tells what its button holds as well
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads the house: good_night
    Then the house should eventually be led by
      | key | gesture     | verb       | button  |
      | 1   | short_press | good_night | current |

  @id:ROOM-147
  Scenario: A deleted room names the buttons that still light it, until their keys are cleared
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: on
    And I note what button 5 has written
    And I delete room 1
    Then the answer should name the keys
      | key | gesture     | verb | button |
      | 1   | short_press | on   | older  |
    And button 5 should write nothing more
    When I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the buttons sent no lamp command

  @id:ROOM-148
  Scenario: A key with work of its own for the time without a controller waits for nothing
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And I save {"room":{"room_id":1,"verb":"toggle"},"without_controller":{"same":false,"action":{"condition":{"kind":"always"},"repeats":false,"lit":[{"command":"max","target":{"scope":"short","address":21}}],"dark":[]}}} to key 0 of button 5 for a short_press
    And room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 200   | 3     |
    Then room 1 should be led by
      | key | gesture     | verb   | button |
      | 1   | short_press | toggle | -      |
