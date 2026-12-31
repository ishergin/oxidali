@stage-R20
Feature: Rooms — a key that only brightens and one that only dims

  Two keys of a room change its brightness while they are held, each always
  its own way. What is lit changes, the dark is lit only by the brightening
  one, and nothing goes out.

  @id:ROOM-100
  Scenario: A held key brightens what is lit and goes the same way when it is held again
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And another master has set lamp 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | -     | 3     |
      | lamp 3 | 60    | 3     |
    And key 3 leads room 1: dim_up
    When key 3 is held down
    Then the lamps should be told "0101, 0301" and nothing more
    When key 3 is held on
    Then the lamps should be told "0101, 0301, 0101, 0301" and nothing more
    When key 3 is let go
    And key 3 is held down
    Then the lamps should be told "0101, 0301, 0101, 0301, 0101, 0301" and nothing more

  @id:ROOM-101
  Scenario: A key that brightens lights a dark room from the minimum of its lamps
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | -     | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 3 leads room 1: dim_up
    When key 3 is held down
    Then the lamps should be told "0108, 0508" and nothing more
    When key 3 is held on
    Then the lamps should be told "0108, 0508, 0101, 0501" and nothing more

  @id:ROOM-102
  Scenario: At night the key that brightens lights the lamps of the night
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | -     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | -     |
    And key 3 leads room 1: dim_up
    When I begin the night in the house
    Then it should be night everywhere
    When key 3 is held down
    Then the lamps should be told "0308" and nothing more

  @id:ROOM-103
  Scenario: A key that dims goes down each time and puts nothing out
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 4 leads room 1: dim_down
    When key 4 is held down
    Then the lamps should be told "0102, 0302" and nothing more
    When key 4 is held on
    Then the lamps should be told "0102, 0302, 0102, 0302" and nothing more
    When key 4 is let go
    And key 4 is held down
    Then the lamps should be told "0102, 0302, 0102, 0302, 0102, 0302" and nothing more

  @id:ROOM-104
  Scenario: A key that dims sends nothing to a dark room
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 4 leads room 1: dim_down
    When key 4 is held down
    And key 4 is held on
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-105
  Scenario: Of two keys held at once the one held later acts, until the other is held anew
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 3 leads room 1: dim_up
    And key 4 leads room 1: dim_down
    When key 3 is held down
    Then the lamps should be told "0101" and nothing more
    When key 4 is held down
    And key 3 is held on
    Then the lamps should be told "0101, 0102" and nothing more
    When key 4 is let go
    And key 3 is held on
    Then the lamps should be told "0101, 0102" and nothing more
    When key 3 is let go
    And key 3 is held down
    Then the lamps should be told "0101, 0102, 0101" and nothing more

  @id:ROOM-106
  Scenario: A hold whose end was never heard changes nothing once its repeats stop
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 3 leads room 1: dim_up
    When key 3 is held down
    Then the lamps should be told "0101" and nothing more
    When key 3 is held on
    Then the lamps should be told "0101, 0101" and nothing more
    When 30 s pass
    Then the lamps should be told "0101, 0101" and nothing more

  @id:ROOM-107
  Scenario: A key that dims, held while the room is still lighting, lights the rest at once and goes down
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
    And key 1 leads room 1: toggle
    And key 4 leads room 1: dim_down
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When key 4 is held down
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    Given the DALI mock transport trace is cleared
    When key 4 is held on
    Then the lamps should be told "0102, 0302" and nothing more

  @id:ROOM-108
  Scenario: The two keys keep an ordinary action that a controller without rooms can do
    Given lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | -     | 3     |
    When key 3 leads room 1: dim_up
    And key 4 leads room 1: dim_down
    Then room 1 should be led by
      | key | gesture          | verb     |
      | 3   | long_press_start | dim_up   |
      | 4   | long_press_start | dim_down |
    And the JSON pointer "/action/repeats" at "/api/v1/adapters/0/input-devices/5/keys/2/long_press_start" should eventually be "true"
    And the JSON pointer "/action/depends_on/id" at "/api/v1/adapters/0/input-devices/5/keys/2/long_press_start" should eventually be 1
    And the JSON pointer "/action/dark/0/command" at "/api/v1/adapters/0/input-devices/5/keys/2/long_press_start" should eventually be "on_and_step_up"
    And the JSON pointer "/action/lit/1/command" at "/api/v1/adapters/0/input-devices/5/keys/2/long_press_start" should eventually be "up"
    And the JSON pointer "/action/lit/1/command" at "/api/v1/adapters/0/input-devices/5/keys/3/long_press_start" should eventually be "down"

  @id:ROOM-109
  Scenario: Separate lamps take the same two actions
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    When I save {"action":{"kind":"commands","depends_on":{"scope":"virtual_lamp","adapter_id":0,"id":1},"lit":[{"command":"up","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}}],"dark":[{"command":"on_and_step_up","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}}],"repeats":true}} to key 2 of button 5 for a long_press_start
    And I save {"action":{"kind":"commands","depends_on":null,"lit":[{"command":"down","target":{"scope":"virtual_lamp","adapter_id":0,"id":2}}],"dark":[],"repeats":true}} to key 3 of button 5 for a long_press_start
    And key 3 is held down
    Then the lamps should be told "0108" and nothing more
    When another master sets lamp 1 to level 50
    And key 3 is held on
    Then the lamps should be told "0101" and nothing more
    When another master sets lamp 2 to level 50
    And key 4 is held down
    And key 4 is held on
    Then the lamps should be told "0302, 0302" and nothing more

  @id:ROOM-110
  Scenario: A lamp whose first command never reached it is lit by the next hold
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And key 3 leads room 1: dim_up
    And the line does not carry the next frame, lamp 1 lit from its minimum
    When key 3 is held down
    Then the DALI mock transport forward trace should eventually be exactly "0108"
    Given the DALI mock transport trace is cleared
    When key 3 is held on
    Then no lamp should be spoken to for 400 ms
    When key 3 is let go
    And key 3 is held down
    Then the lamps should be told "0108" and nothing more

  @id:ROOM-111
  Scenario: A room put out by another key stays dark while the brightening one is still held
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And key 3 leads room 1: dim_up
    When key 3 is held down
    Then the lamps should be told "0101" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0101, 0000" and nothing more
    When key 3 is held on
    Then the lamps should be told "0101, 0000" and nothing more
    When key 3 is let go
    And key 3 is held down
    Then the lamps should be told "0101, 0000, 0108" and nothing more
