@stage-R20
Feature: Rooms — the one table of brightness

  A room names its lights and the level of each, the usual one and the one at
  night. The table only says; saving it, changing it and deleting a room touch
  no lamp.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 5 exist

  @id:ROOM-001
  Scenario: A saved room reads back as it was saved, and nothing goes to the bus
    Given adapter 0 desired membership includes virtual lamp 3 in group 2
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I note what the lamps were sent
    And I add a room "Hall"
    Then the response status should be 200
    And the answer should say {"id":1,"name":"Hall","off_order":"reversed","pause_ms":0,"rows":[]}
    When I light room 1 by
      | light     | usual | night | pause |
      | lamp 1    | 200   | 3     | -     |
      | group 2   | 180   | -     | 1500  |
      | channel 5 | -     | 1     | 0     |
    Then the response status should be 200
    When I change room 1 to {"off_order":"same","pause_ms":300}
    Then the response status should be 200
    And room 1 should say {"name":"Hall","off_order":"same","pause_ms":300}
    And room 1 should be lit by
      | light     | usual | night | pause |
      | lamp 1    | 200   | 3     | -     |
      | group 2   | 180   | -     | 1500  |
      | channel 5 | -     | 1     | 0     |
    And the rooms should be "1 Hall"
    And the lamps should be sent nothing more for 300 ms

  @id:ROOM-002
  Scenario: The new level of a lamp that is lit does not move it
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a successful target-state script for level 100 on short address 0
    When I PUT JSON {"power":"on","level":100} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the virtual lamp 1 runtime level should eventually be 100
    When I note what the lamps were sent
    And I light room 1 by
      | light  | usual | night |
      | lamp 1 | 200   | 9     |
    Then the response status should be 200
    And the lamps should be sent nothing more for 300 ms

  @id:ROOM-003
  Scenario: Deleting a room leaves its lamps alone and frees its lights
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Kitchen" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a successful target-state script for level 100 on short address 0
    When I PUT JSON {"power":"on","level":100} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the virtual lamp 1 runtime level should eventually be 100
    When I note what the lamps were sent
    And I delete room 1
    Then the response status should be 200
    And the rooms should be "2 Kitchen"
    When I send a GET request to "/api/v1/rooms/1"
    Then the response status should be 404
    And the JSON error should be "not_found"
    When I light room 2 by
      | light  | usual | night |
      | lamp 1 | 50    | 1     |
    Then the response status should be 200
    When I add a room "Porch"
    Then the rooms should be "1 Porch, 2 Kitchen"
    And the lamps should be sent nothing more for 300 ms

  @id:ROOM-004
  Scenario: A restart keeps the rooms, their order and their numbers
    Given room 1 "Porch" is lit by
      | light     | usual | night |
      | channel 3 | 90    | 8     |
    And room 2 "Hall" is lit by
      | light   | usual | night | pause |
      | lamp 2  | 254   | -     | 200   |
      | lamp 1  | 10    | 1     | -     |
      | group 4 | -     | 2     | 0     |
    When I delete room 1
    And I change room 2 to {"off_order":"same","pause_ms":60000}
    And I add a room "Bedroom"
    And I restart the host stack
    Then the rooms should be "1 Bedroom, 2 Hall"
    And room 1 should say {"off_order":"reversed","pause_ms":0,"rows":[]}
    And room 2 should say {"off_order":"same","pause_ms":60000}
    And room 2 should be lit by
      | light   | usual | night | pause |
      | lamp 2  | 254   | -     | 200   |
      | lamp 1  | 10    | 1     | -     |
      | group 4 | -     | 2     | 0     |

  @id:ROOM-005
  Scenario Outline: A value the table does not take is refused by name and changes nothing
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I change room 1 to <change>
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    And the answer should say {"field":"<field>","message":"<field>"}
    And the rooms should be "1 Hall"
    And room 1 should be lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |

    Examples:
      | change                                                                                                                                                                                                                                           | field                |
      | {"name":""}                                                                                                                                                                                                                                      | name                 |
      | {"name":" Hall"}                                                                                                                                                                                                                                 | name                 |
      | {"name":"A name of sixty-five bytes, one byte more than a room can carry.."}                                                                                                                                                                     | name                 |
      | {"off_order":"backwards"}                                                                                                                                                                                                                        | off_order            |
      | {"pause_ms":60100}                                                                                                                                                                                                                               | pause_ms             |
      | {"pause_ms":150}                                                                                                                                                                                                                                 | pause_ms             |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":0,"night":3,"pause_ms":null,"nightlight":false}]}                                                                                                                      | rows[0].usual        |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":100,"night":255,"pause_ms":null,"nightlight":false}]}                                                                                                                  | rows[0].night        |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":100,"night":3,"pause_ms":60100,"nightlight":false}]}                                                                                                                   | rows[0].pause_ms     |
      | {"rows":[{"target":{"scope":"broadcast","adapter_id":0},"usual":100,"night":3,"pause_ms":null,"nightlight":false}]}                                                                                                                              | rows[0].target       |
      | {"rows":[{"target":{"scope":"group","adapter_id":0,"id":16},"usual":100,"night":3,"pause_ms":null,"nightlight":false}]}                                                                                                                          | rows[0].target       |
      | {"name":"ééééééééééééééééééééééééééééééééé"}                                                                                                                                                                                                     | name                 |
      | {"rows":{}}                                                                                                                                                                                                                                      | rows                 |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":100,"pause_ms":null,"nightlight":false}]}                                                                                                                              | rows[0].night        |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":"100","night":3,"pause_ms":null,"nightlight":false}]}                                                                                                                  | rows[0].usual        |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":100,"night":3,"pause_ms":null,"nightlight":false,"fade":1}]}                                                                                                           | rows[0].fade         |
      | {"rows":[{"target":{"scope":"channel","id":5},"usual":100,"night":3,"pause_ms":null,"nightlight":false}]}                                                                                                                                        | rows[0].target.scope |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":100,"night":3,"pause_ms":null,"nightlight":false},{"target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"usual":100,"night":3,"pause_ms":null,"nightlight":false}]} | rows[1].target       |

  @id:ROOM-006
  Scenario: A new room takes a name nobody has, and nothing else
    When I add a room ""
    Then the response status should be 422
    And the answer should say {"field":"name"}
    When I add a room "Hall"
    And I add a room "Hall"
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"room_name_taken","field":"name","room_id":1}
    When I add a room "Kitchen"
    And I change room 2 to {"name":"Hall"}
    Then the response status should be 409
    And the answer should say {"message":"room_name_taken","room_id":1}
    When I change room 2 to {"name":"A name of sixty-four bytes, exactly as many as a room can carry."}
    Then the response status should be 200
    When I change room 2 to {"name":"Kitchen"}
    And I POST JSON {"name":"Porch","pause_ms":100} to "/api/v1/rooms"
    Then the response status should be 422
    And the JSON error should be "unsupported_field"
    And the rooms should be "1 Hall, 2 Kitchen"

  @id:ROOM-007
  Scenario: The room after the last one is refused with the limit
    Given there are 32 rooms
    When I add a room "One too many"
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"rooms_limit_reached","limit":32}
    When I delete room 7
    And I add a room "One in its place"
    Then the response status should be 200
    And the answer should say {"id":7,"name":"One in its place"}

  @id:ROOM-008
  Scenario: The row after the last one is refused with the limit, wherever it is added
    Given virtual lamps 6 to 49 exist
    And there are 2 rooms
    And room 1 is lit by channels 0 to 62, groups 0 to 15 and lamps 1 to 48
    When I light room 2 by
      | light      | usual |
      | channel 63 | 10    |
    Then the response status should be 200
    When I light room 2 by
      | light      | usual |
      | channel 63 | 10    |
      | lamp 49    | 10    |
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"room_rows_limit_reached","limit":128}
    And room 2 should be lit by
      | light      | usual |
      | channel 63 | 10    |

  @id:ROOM-009
  Scenario: Of two screens that change one room the second is told that it saw an old one
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When another screen opens room 1
    And I change room 1 to {"pause_ms":500}
    Then the response status should be 200
    When the other screen changes that room to {"name":"Corridor"}
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"room_stale_revision"}
    When the other screen deletes that room
    Then the response status should be 409
    And the answer should say {"message":"room_stale_revision"}
    And room 1 should say {"name":"Hall","pause_ms":500}
    When another screen opens room 1
    And I delete room 1
    And the other screen changes that room to {"name":"Corridor"}
    Then the response status should be 404
    And the rooms should be ""

  @id:ROOM-016
  Scenario: A request that names no room or leaves something unsaid is refused
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I send a GET request to "/api/v1/rooms/0"
    Then the response status should be 400
    And the JSON error should be "invalid_resource_id"
    When I DELETE JSON {"revision":1} to "/api/v1/rooms/33"
    Then the response status should be 400
    And the JSON error should be "invalid_resource_id"
    When I send a GET request to "/api/v1/rooms/32"
    Then the response status should be 404
    And the JSON error should be "not_found"
    When I PUT JSON {"revision":1,"name":"Hall","off_order":"same","pause_ms":0,"rows":[],"night":{"begins":"with_the_house"},"colour":4000} to "/api/v1/rooms/1"
    Then the response status should be 400
    And the JSON error should be "unknown_field"
    When I PUT JSON {"id":1,"revision":1,"name":"Hall","off_order":"same","pause_ms":0,"rows":[],"night":{"begins":"with_the_house"}} to "/api/v1/rooms/1"
    Then the response status should be 422
    And the JSON error should be "unsupported_field"
    When I PUT JSON {"revision":1,"name":"Hall","off_order":"same","rows":[],"night":{"begins":"with_the_house"}} to "/api/v1/rooms/1"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"pause_ms"}
    When I PUT JSON {"name":"Hall","off_order":"same","pause_ms":0,"rows":[],"night":{"begins":"with_the_house"}} to "/api/v1/rooms/1"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"revision"}
    When I DELETE JSON {} to "/api/v1/rooms/1"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"revision"}
    When I send a DELETE request to "/api/v1/rooms/1"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"revision"}
    And the rooms should be "1 Hall"
    And room 1 should be lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
