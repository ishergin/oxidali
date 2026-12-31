@stage-R20
Feature: Rooms — which key leads which room

  A key leads a room by the same save that gives it an action, keeps an
  ordinary action beside the room for a controller without rooms, and is
  chosen by a press on the wall.

  @id:ROOM-060
  Scenario: A key saved for a room is told by the key and by the room
    Given lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When key 1 leads room 1: toggle
    And key 4 leads room 1: dim
    Then the JSON pointer "/room/room_id" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 1
    And the JSON pointer "/room/verb" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "commands"
    And the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/1/short_press" should eventually be null
    And room 1 should be led by
      | key | gesture          | verb   |
      | 1   | short_press      | toggle |
      | 4   | long_press_start | dim    |

  @id:ROOM-061
  Scenario: A key that has other work says which, and takes the room only when told to replace it
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":2}],"level":50}} to key 0 of button 5 for a short_press
    And I PUT JSON {"room":{"room_id":1,"verb":"toggle"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON error should be "conflict"
    And the JSON pointer "/message" should be "key_taken"
    And the JSON pointer "/key/action/kind" should be "on"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0232"
    Given the DALI mock transport trace is cleared
    When I save {"room":{"room_id":1,"verb":"toggle"},"replace":true} to key 0 of button 5 for a short_press
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"

  @id:ROOM-062
  Scenario: A key of another controller of the cluster is refused with the cause
    Given lamps 1 to 1 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON {"room":{"room_id":1,"verb":"toggle"},"node":7} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "key_of_another_node"
    And the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null

  @id:ROOM-063
  Scenario Outline: A key does not lead a room it cannot
    Given lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON <save> to "/api/v1/adapters/0/input-devices/5/keys/0/<gesture>"
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    And the JSON pointer "/message" should be "<field>"
    And the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/0/<gesture>" should eventually be null

    Examples:
      | save                                                             | gesture          | field        |
      | {"room":{"room_id":2,"verb":"toggle"}}                           | short_press      | room.room_id |
      | {"room":{"room_id":1,"verb":"dim"}}                              | short_press      | room.verb    |
      | {"room":{"room_id":1,"verb":"dim_up"}}                           | short_press      | room.verb    |
      | {"room":{"room_id":1,"verb":"dim_down"}}                         | double_press     | room.verb    |
      | {"room":{"room_id":1,"verb":"blink"}}                            | short_press      | room.verb    |
      | {"room":{"room_id":1,"verb":"toggle"},"action":{"kind":"off","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":2}]}} | short_press | action |

  @id:ROOM-064
  Scenario: A key pressed while the screen waits for it switches nothing until it is let go
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    When I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":2}],"level":50}} to key 1 of button 5 for a short_press
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    And the DALI mock transport trace is cleared
    When the screen waits for a key for 60 s
    And key 1 is pressed
    Then the WebSocket client should receive a "DaliInputEventObservedEvent" frame on channel "input"
    When key 2 is pressed
    And key 1 goes down
    Then no lamp should be spoken to for 800 ms
    When the screen waits for a key no more
    And key 1 goes up
    And key 1 is pressed
    Then no lamp should be spoken to for 400 ms
    When key 1 is pressed
    And key 2 is pressed
    Then the lamps should end on "0064, 0232"

  @id:ROOM-065
  Scenario: A screen that went away lets the keys work once its wait is over
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    When the screen waits for a key for 60 s
    And 59 s pass
    And key 1 is pressed
    Then no lamp should be spoken to for 400 ms
    When 5 s pass
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"

  @id:ROOM-066
  Scenario Outline: The wait for a key is a number of seconds
    When I PUT JSON <body> to "/api/v1/rooms/key-choice"
    Then the response status should be <status>

    Examples:
      | body             | status |
      | {"seconds":1}    | 204    |
      | {"seconds":120}  | 204    |
      | {"seconds":0}    | 422    |
      | {"seconds":121}  | 422    |
      | {}               | 422    |

  @id:ROOM-067
  Scenario: A room that is deleted frees its keys and names them
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: toggle
    And key 2 leads room 2: toggle
    And an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    When I delete room 1
    Then the response status should be 200
    And the WebSocket client should receive a "KeyActionsChangedEvent" frame on channel "input" whose payload "short_address" is 5
    And the answer should name the keys
      | key | gesture     | verb   |
      | 1   | short_press | toggle |
    And the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    And the JSON pointer "/action" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    When key 1 is pressed
    Then no lamp should be spoken to for 400 ms
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0250"

  @id:ROOM-068
  Scenario: A room deleted while it is lighting lights no further
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | -     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    Given the DALI mock transport trace is cleared
    When I delete room 1
    And 30 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-069
  Scenario: A key takes a room that lights nothing only to put it out
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 100
    And room 1 "Bath" is lit by
      | light  | usual | night |
      | lamp 1 | -     | 3     |
    When I PUT JSON {"room":{"room_id":1,"verb":"toggle"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 422
    And the JSON error should be "room_has_no_light"
    And the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    When key 1 leads room 1: off
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0000"

  @id:ROOM-070
  Scenario: A key of one room goes to another only when told to replace it, and changes its verb without asking
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: toggle
    When key 1 leads room 1: on
    And I PUT JSON {"room":{"room_id":2,"verb":"on"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "key_taken"
    And the JSON pointer "/key/room/verb" should be "on"
    And the JSON pointer "/room/room_id" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 1
    When I save {"room":{"room_id":2,"verb":"on"},"replace":true} to key 0 of button 5 for a short_press
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0250"
