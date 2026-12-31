@stage-R20
Feature: Master switches — the keys that lead them

  A key leads a master switch the way it leads a room: the binding is saved with
  the key, and it is told both by the key and by the switch.

  Background:
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And master 1 "Floor" is
      | row    |
      | room 1 |

  @id:MASTER-070
  Scenario: A key saved for a master switch is told by the key and by the switch
    When key 1 leads master 1: toggle
    And key 4 held down leads master 1: off
    Then the JSON pointer "/master/master_id" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 1
    And the JSON pointer "/master/verb" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    And the JSON pointer "/master" at "/api/v1/adapters/0/input-devices/5/keys/1/short_press" should eventually be null
    And master 1 should be led by
      | key | gesture          | verb   |
      | 1   | short_press      | toggle |
      | 4   | long_press_start | off    |
    And room 1 should be led by
      | key | gesture | verb |

  @id:MASTER-071
  Scenario Outline: A key does not lead a master switch it cannot
    When I PUT JSON <save> to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    And the JSON pointer "/message" should be "<field>"
    And the JSON pointer "/master" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null

    Examples:
      | save                                                                             | field            |
      | {"master":{"master_id":2,"verb":"toggle"}}                                       | master.master_id |
      | {"master":{"master_id":9,"verb":"toggle"}}                                       | master.master_id |
      | {"master":{"master_id":1,"verb":"dim"}}                                          | master.verb      |
      | {"master":{"master_id":1,"verb":"usual_on"}}                                     | master.verb      |
      | {"master":{"master_id":1,"verb":"good_night"}}                                   | master.verb      |
      | {"master":{"master_id":1,"verb":"toggle"},"room":{"room_id":1,"verb":"toggle"}}  | master           |
      | {"room":{"room_id":101,"verb":"toggle"}}                                         | room.room_id     |

  @id:MASTER-072
  Scenario: A master switch that is deleted frees its keys and names them
    Given key 1 leads master 1: toggle
    And key 2 leads room 1: toggle
    When I delete master 1
    Then the response status should be 200
    And the answer should name the keys
      | key | gesture     | verb   |
      | 1   | short_press | toggle |
    And the JSON pointer "/master" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    When key 1 is pressed
    Then no lamp should be spoken to for 400 ms
    When key 2 is pressed
    Then the lamps should be told "0064" and nothing more

  @id:MASTER-073
  Scenario: A key that has other work says which, and takes the master switch only when told to replace it
    Given key 1 leads room 1: toggle
    When I PUT JSON {"master":{"master_id":1,"verb":"off"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "key_taken"
    And the JSON pointer "/key/room/room_id" should be 1
    When I save {"master":{"master_id":1,"verb":"off"},"replace":true} to key 0 of button 5 for a short_press
    Then the JSON pointer "/room" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    And the JSON pointer "/master/verb" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "off"

  @id:MASTER-074
  Scenario: A key of a long list keeps an ordinary action of its first eight rows, and the press still turns them all
    Given lamps 1 to 12 and a panel are on the line
    And another master has set lamps 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 to level 200
    And master 2 "Long" is
      | row     |
      | lamp 1  |
      | lamp 2  |
      | lamp 3  |
      | lamp 4  |
      | lamp 5  |
      | lamp 6  |
      | lamp 7  |
      | lamp 8  |
      | lamp 9  |
      | lamp 10 |
      | lamp 11 |
      | lamp 12 |
    When key 1 leads master 2: off
    Then the JSON pointer "/master/master_id" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 2
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the answer should say {"action":{"kind":"commands","depends_on":null,"lit":[{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":2}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":3}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":4}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":5}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":6}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":7}},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":8}}],"dark":[],"repeats":false}}
    When key 1 is pressed
    Then the lamps should end on "0000, 0200, 0400, 0600, 0800, 0A00, 0C00, 0E00, 1000, 1200, 1400, 1600"
