@stage-R20
Feature: Rooms — whose lamp it is

  Every lamp has one room. A room may name a lamp by itself or through a group;
  a lamp named by itself belongs there whatever its groups are, and a lamp that
  comes into two rooms through their groups stays with the room that had it.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 5 exist

  @id:ROOM-010
  Scenario: A lamp of another room is refused with the lamp and the room
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Kitchen" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    When I light room 2 by
      | light  | usual | night |
      | lamp 3 | 40    | 4     |
      | lamp 1 | 50    | 5     |
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"room_lamp_taken","field":"rows[1].target","lamp":{"adapter_id":0,"id":1},"room_id":1}
    And room 1 should be lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 should be lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |

  @id:ROOM-011
  Scenario: A group that shares a lamp with another room is refused with that lamp
    Given adapter 0 desired membership includes virtual lamp 1 in group 2
    And adapter 0 desired membership includes virtual lamp 3 in group 2
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 3 | 100   | 3     |
    When I add a room "Kitchen"
    And I light room 2 by
      | light   | usual | night |
      | group 2 | 50    | 5     |
    Then the response status should be 409
    And the answer should say {"message":"room_lamp_taken","field":"rows[0].target","lamp":{"adapter_id":0,"id":3},"room_id":1}
    And room 2 should say {"rows":[]}

  @id:ROOM-012
  Scenario: A group and a channel light one room only
    Given room 1 "Hall" is lit by
      | light     | usual | night |
      | group 2   | 100   | 3     |
      | channel 5 | 100   | 3     |
    When I add a room "Kitchen"
    And I light room 2 by
      | light   | usual | night |
      | group 2 | 50    | 5     |
    Then the response status should be 409
    And the answer should say {"message":"room_light_taken","field":"rows[0].target","room_id":1}
    When I light room 2 by
      | light     | usual | night |
      | channel 5 | 50    | 5     |
    Then the response status should be 409
    And the answer should say {"message":"room_light_taken","field":"rows[0].target","room_id":1}
    And room 1 should be lit by
      | light     | usual | night |
      | group 2   | 100   | 3     |
      | channel 5 | 100   | 3     |
    And room 2 should say {"rows":[]}

  @id:ROOM-013
  Scenario: A lamp that joins the group of another room stays where it is named by itself
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And adapter 0 desired membership includes virtual lamp 2 in group 2
    And room 2 "Kitchen" is lit by
      | light   | usual | night |
      | group 2 | 50    | 5     |
    When adapter 0 desired membership includes virtual lamp 1 in group 2
    And I send a GET request to "/api/v1/rooms/2"
    Then the answer should say {"rows":[{"target":{"scope":"group","adapter_id":0,"id":2},"usual":50,"night":5,"pause_ms":null,"nightlight":false,"usual_by_hcl":false,"hcl_says":[],"hcl_leads_all":false,"comes_on_with":{"own":true,"others":[]},"missing":false,"elsewhere":[{"adapter_id":0,"id":1,"room_id":1}]}]}
    When I change room 2 to {"pause_ms":200}
    Then the response status should be 200
    And the JSON pointer "/rows/0/elsewhere/0/room_id" should be 1
    When I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/elsewhere/0" should be absent

  @id:ROOM-014
  Scenario: A lamp whose groups are in two rooms stays with the room that had it
    Given adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 2
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 2 | 100   | 3     |
    And room 2 "Kitchen" is lit by
      | light   | usual | night |
      | group 3 | 50    | 5     |
    Given adapter 0 desired membership includes virtual lamp 1 in groups 2 and 3
    When I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/elsewhere/0/id" should be 1
    And the JSON pointer "/rows/0/elsewhere/0/room_id" should be 2
    When I send a GET request to "/api/v1/rooms/2"
    Then the JSON pointer "/rows/0/elsewhere/0" should be absent
    When I restart the host stack
    And I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/elsewhere/0/room_id" should be 2
    When adapter 0 desired membership includes virtual lamp 1 in group 2
    And I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/elsewhere/0" should be absent

  @id:ROOM-015
  Scenario: A lamp the controller does not know is refused, and one it forgot later is marked
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 90    | 2     |
    When I light room 1 by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 9 | 90    | 2     |
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","message":"room_light_unknown","field":"rows[1].target"}
    When I change room 1 to {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":2,"id":1},"usual":100,"night":3,"pause_ms":null,"nightlight":false}]}
    Then the response status should be 422
    And the answer should say {"message":"room_light_unknown","field":"rows[0].target"}
    When I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/2"
    Then the response status should be 204
    When I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/missing" should be false
    And the JSON pointer "/rows/1/missing" should be true
    When I change room 1 to {"pause_ms":400}
    Then the response status should be 200
    And room 1 should be lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 90    | 2     |

  @id:ROOM-017
  Scenario: A lamp that joins the groups of two rooms at once goes to the one with the lower number
    Given room 1 "Hall" is lit by
      | light   | usual | night |
      | group 2 | 100   | 3     |
    And room 2 "Kitchen" is lit by
      | light   | usual | night |
      | group 3 | 50    | 5     |
    Given adapter 0 desired membership includes virtual lamp 1 in groups 2 and 3
    When I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/elsewhere/0" should be absent
    When I send a GET request to "/api/v1/rooms/2"
    Then the JSON pointer "/rows/0/elsewhere/0/id" should be 1
    And the JSON pointer "/rows/0/elsewhere/0/room_id" should be 1
