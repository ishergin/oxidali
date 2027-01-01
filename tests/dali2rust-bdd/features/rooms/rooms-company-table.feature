@stage-R20
Feature: Rooms — what a light comes on with

  The sources of a light are a part of its row: at most four, each of them
  another light or room, and no chain of them. What a source was and is no
  longer stays in the row with its trouble named.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 9 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Balcony" is lit by
      | light  | usual | night | with                   | own |
      | lamp 2 | 80    | 2     | room 1, lamp 9 at night | no  |

  @id:ROOM-241
  Scenario: The sources of a light are saved with its row and outlive a restart
    Then room 2 should say {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":2},"usual":80,"night":2,"pause_ms":null,"nightlight":false,"usual_by_hcl":false,"hcl_says":[],"hcl_leads_all":false,"comes_on_with":{"own":false,"others":[{"source":{"scope":"room","id":1},"when":"always","trouble":null},{"source":{"scope":"virtual_lamp","adapter_id":0,"id":9},"when":"at_night","trouble":null}]},"missing":false,"elsewhere":[]}]}
    When I export "/api/v1/config/slices/rooms" once it is stored and keep the body
    And I restart the host stack
    And I send a GET request to "/api/v1/rooms/2"
    Then the JSON pointer "/rows/0/comes_on_with/own" should be false
    And the JSON pointer "/rows/0/comes_on_with/others/1/when" should be "at_night"

  @id:ROOM-242
  Scenario: A save that says nothing of the sources keeps them
    When I light room 2 by
      | light  | usual | night |
      | lamp 3 | 50    | 5     |
      | lamp 2 | 70    | 1     |
    Then the response status should be 200
    And the JSON pointer "/rows/0/comes_on_with/own" should be true
    And the JSON pointer "/rows/1/comes_on_with/own" should be false
    And the JSON pointer "/rows/1/comes_on_with/others/0/source/id" should be 1

  @id:ROOM-243
  Scenario: A light does not come on with itself, with its own room or with a light that is led itself
    When I light room 2 by
      | light  | usual | night | with           |
      | lamp 2 | 80    | 2     | room 1, lamp 2 |
    Then the response status should be 422
    And the answer should say {"message":"room_source_cannot_lead","field":"rows[0].comes_on_with.others[1].source"}
    When I light room 2 by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 2     | room 2 |
    Then the response status should be 422
    And the answer should say {"message":"room_source_cannot_lead","field":"rows[0].comes_on_with.others[0].source"}
    When I light room 1 by
      | light  | usual | night | with   |
      | lamp 1 | 100   | 3     | lamp 2 |
    Then the response status should be 422
    And the answer should say {"message":"room_source_cannot_lead","field":"rows[0].comes_on_with.others[0].source"}

  @id:ROOM-244
  Scenario: A lamp that leads another light cannot be led
    Given I change room 1 to {}
    When I add a room "Porch"
    And I light room 3 by
      | light  | usual | night | with   |
      | lamp 9 | 40    | 1     | room 1 |
    Then the response status should be 409
    And the answer should say {"message":"room_light_leads_another","field":"rows[0].comes_on_with.others","room_id":2}

  @id:ROOM-245
  Scenario: A fifth source and a source that is not there are refused
    When I light room 2 by
      | light  | usual | night | with                                   |
      | lamp 2 | 80    | 2     | room 1, lamp 5, lamp 6, lamp 7, lamp 8 |
    Then the response status should be 422
    And the answer should say {"message":"rows[0].comes_on_with.others"}
    When I light room 2 by
      | light  | usual | night | with           |
      | lamp 2 | 80    | 2     | room 1, room 7 |
    Then the response status should be 422
    And the answer should say {"message":"room_source_unknown","field":"rows[0].comes_on_with.others[1].source"}
    When I light room 2 by
      | light  | usual | night | with    |
      | lamp 2 | 80    | 2     | lamp 40 |
    Then the response status should be 422
    And the answer should say {"message":"room_source_unknown","field":"rows[0].comes_on_with.others[0].source"}

  @id:ROOM-246
  Scenario: A source that was deleted leaves the others in force
    When I delete room 1
    And I send a GET request to "/api/v1/rooms/2"
    Then the JSON pointer "/rows/0/comes_on_with/others/0/source/scope" should be "virtual_lamp"
    And the JSON pointer "/rows/0/comes_on_with/others/0/trouble" should be null
    And the JSON pointer "/rows/0/comes_on_with/others/1" should be absent
    When I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/9"
    And I send a GET request to "/api/v1/rooms/2"
    Then the JSON pointer "/rows/0/comes_on_with/others/0/source/scope" should be "virtual_lamp"
    And the JSON pointer "/rows/0/comes_on_with/others/0/trouble" should be "missing"
    When I change room 2 to {"name":"Loggia"}
    Then the response status should be 200

  @id:ROOM-247
  Scenario: A light after sunset is refused while nobody knows where home is
    When I light room 2 by
      | light  | usual | night | with                        |
      | lamp 2 | 80    | 2     | lamp 9, room 1 after sunset |
    Then the response status should be 422
    And the answer should say {"message":"home_place_unknown","field":"rows[0].comes_on_with.others[1].when"}
    Given the sun is up from six to six at home
    When I light room 2 by
      | light  | usual | night | with                        |
      | lamp 2 | 80    | 2     | lamp 9, room 1 after sunset |
    Then the response status should be 200
