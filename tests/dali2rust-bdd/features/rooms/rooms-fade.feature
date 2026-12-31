@stage-R20
Feature: Rooms — how smoothly the lamps of a room change

  The fade time, the extended fade time and the fade rate belong to each
  lamp. A room shows what its lamps hold and writes the chosen values into
  all of them in one operation, which says what became of every lamp.

  Background:
    Given lamps 1 to 3 and a panel are on the line
    And the lamps hold
      | lamp | time | extended | rate |
      | 1    | 0    | 0        | 7    |
      | 2    | 1400 | 0        | 7    |
      | 3    | 0    | 500      | 5    |

  @id:ROOM-120
  Scenario: One second is written into every lamp of a room and read back
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | -     |
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the response status should be 202
    And the JSON field "type" should be "room_fade"
    And the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome |
      | lamp 1 | written |
      | lamp 2 | written |
      | lamp 3 | written |
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 1000 | 0        | 7    |
      | 2    | 1000 | 0        | 7    |
      | 3    | 1000 | 500      | 5    |
    And room 1 should show the fades
      | lamp | time | extended | rate |
      | 1    | 1000 | -        | -    |
      | 2    | 1000 | -        | -    |
      | 3    | 1000 | -        | -    |

  @id:ROOM-121
  Scenario: The extended fade time is written before the fade time that makes it work
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps should be told "A312, 0330, 0330, A300, 032E, 032E" and nothing more
    And the lamps should hold
      | lamp | time | extended | rate |
      | 2    | 0    | 300      | 7    |
    And room 1 should show the fades
      | lamp | time | extended | rate |
      | 2    | 0    | 300      | -    |

  @id:ROOM-122
  Scenario: No fade at all is both times at zero
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | 3     |
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":0} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps should hold
      | lamp | time | extended | rate |
      | 2    | 0    | 0        | 7    |
      | 3    | 0    | 0        | 5    |

  @id:ROOM-123
  Scenario: A value left as it is is not written
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 3 | 60    | 3     |
    When I POST JSON {"fade_time_ms":1000,"extended_fade_time_ms":null} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps should be told "A302, 012E, 012E, A302, 052E, 052E" and nothing more
    When I POST JSON {"fade_time_ms":null,"extended_fade_time_ms":null,"fade_rate":null} to "/api/v1/rooms/1/fade"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","message":"nothing_to_write"}
    And the lamps should be told "A302, 012E, 012E, A302, 052E, 052E" and nothing more

  @id:ROOM-124
  Scenario: Only the speed of a held key is changed
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 3 | 60    | 3     |
    When I POST JSON {"fade_rate":9} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps should be told "A309, 012F, 012F, A309, 052F, 052F" and nothing more
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 0    | 0        | 9    |
      | 3    | 0    | 500      | 9    |

  @id:ROOM-125
  Scenario: A group of the room is written lamp by lamp
    Given lamps 1 to 3 are in group 2
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | lamp 3  | 60    | 3     |
      | group 2 | 100   | 3     |
    When I POST JSON {"fade_time_ms":2000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome |
      | lamp 3 | written |
      | lamp 1 | written |
      | lamp 2 | written |
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 2000 | 0        | 7    |
      | 2    | 2000 | 0        | 7    |
      | 3    | 2000 | 500      | 5    |

  @id:ROOM-126
  Scenario: A room names the lamp with a time of its own until the room is written
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300} to "/api/v1/adapters/0/physical-devices/1/write-attributes"
    Then the last operation eventually succeeds
    And room 1 should show the fades
      | lamp | time | extended | rate |
      | 1    | 1000 | -        | -    |
      | 2    | 0    | 300      | -    |
    When I note what the lamps were sent
    And I change room 1 to {"name":"Hallway"}
    Then the response status should be 200
    And the lamps should be sent nothing more for 500 ms
    And room 1 should show the fades
      | lamp | time | extended | rate |
      | 1    | 1000 | -        | -    |
      | 2    | 0    | 300      | -    |
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And room 1 should show the fades
      | lamp | time | extended | rate |
      | 1    | 1000 | -        | -    |
      | 2    | 1000 | 300      | -    |

  @id:ROOM-127
  Scenario: A lamp that does not confirm is named with the cause and the others are written
    Given lamp 1 keeps its own fade
    And lamp 2 answers nothing about its fade
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | 3     |
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually fails
    And the lamps of the room should have been
      | light  | outcome | why                |
      | lamp 3 | written |                    |
      | lamp 1 | failed  | verify_failed      |
      | lamp 2 | failed  | verify_unanswered  |
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 0    | 0        | 7    |
      | 3    | 1000 | 500      | 5    |
    And room 1 should show the fades
      | lamp | time | extended | rate |
      | 1    | -    | -        | -    |
      | 2    | -    | -        | -    |
      | 3    | 1000 | -        | -    |

  @id:ROOM-128
  Scenario: A lamp without the extended fade time keeps the time it has
    Given lamp 2 has no extended fade time
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | 3     |
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome | why                   |
      | lamp 1 | written |                       |
      | lamp 3 | written |                       |
      | lamp 2 | skipped | no_extended_fade_time |
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 0    | 300      | 7    |
      | 2    | 1400 | none     | 7    |
      | 3    | 0    | 300      | 5    |
    And lamp 2 should have been sent no fade

  @id:ROOM-129
  Scenario: The lamps of a channel of the cluster are not written and are named
    Given room 1 "Hall" is lit by
      | light     | usual | night |
      | channel 5 | 100   | 3     |
      | lamp 1    | 100   | 3     |
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light     | outcome | why             |
      | lamp 1    | written |                 |
      | channel 5 | skipped | cluster_channel |
    And the lamps should be told "A302, 012E, 012E" and nothing more
    And room 1 should name channels 5 as set elsewhere

  @id:ROOM-130
  Scenario: A key pressed while the lamps are written goes before the next value
    Given another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | 3     |
    And key 3 leads room 1: toggle
    And the DALI transport parks the next exchange for 500 milliseconds
    When I POST JSON {"fade_time_ms":1000,"fade_rate":9} to "/api/v1/rooms/1/fade"
    Then the DALI transport eventually holds an exchange
    When key 3 is pressed
    Then the last operation eventually succeeds
    And frame 0064 should have gone before frame 012F
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 1000 | 0        | 9    |
      | 2    | 1000 | 0        | 9    |
      | 3    | 1000 | 500      | 9    |

  @id:ROOM-131
  Scenario: A room that is being written is busy
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    And the DALI transport blocks indefinitely
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the response status should be 202
    And the DALI transport eventually holds an exchange
    When I POST JSON {"fade_time_ms":2000} to "/api/v1/rooms/1/fade"
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"room_fade_running"}
    When I POST JSON {"fade_time_ms":2000} to "/api/v1/rooms/2/fade"
    Then the response status should be 202
    When the DALI transport unblocks
    Then every operation eventually finishes
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 1000 | 0        | 7    |
      | 2    | 2000 | 0        | 7    |

  @id:ROOM-132
  Scenario: An extended fade time beside a fade time is held and does not work yet
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I POST JSON {"fade_time_ms":1000,"extended_fade_time_ms":300} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome | why            |
      | lamp 1 | written | extended waits |
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 1000 | 300      | 7    |
    When I POST JSON {"extended_fade_time_ms":500} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome | why            |
      | lamp 1 | written | extended waits |

  @id:ROOM-133
  Scenario: The fade of one lamp is changed on its own page
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300} to "/api/v1/adapters/0/physical-devices/1/write-attributes"
    Then the last operation eventually succeeds
    And the lamps should be told "A312, 0330, 0330, A300, 032E, 032E" and nothing more
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 0    | 0        | 7    |
      | 2    | 0    | 300      | 7    |
      | 3    | 0    | 500      | 5    |

  @id:ROOM-134
  Scenario Outline: A fade beyond what a lamp can hold is refused with its bounds
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I POST JSON <body> to "/api/v1/rooms/1/fade"
    Then the response status should be <status>
    And the answer should say <answer>
    When I note what the lamps were sent
    Then the lamps should be sent nothing more for 300 ms

    Examples:
      | body                              | status | answer                                                                                  |
      | {"extended_fade_time_ms":960001}  | 422    | {"error":"invalid_value","field":"extended_fade_time_ms","least":0,"most":960000}       |
      | {"fade_time_ms":90501}            | 422    | {"error":"invalid_value","field":"fade_time_ms","least":0,"most":90500}                 |
      | {"fade_rate":0}                   | 422    | {"error":"invalid_value","field":"fade_rate","least":1,"most":15}                       |
      | {"fade_rate":16}                  | 422    | {"error":"invalid_value","field":"fade_rate","least":1,"most":15}                       |
      | {}                                | 422    | {"error":"invalid_value","message":"nothing_to_write"}                                  |

  @id:ROOM-135
  Scenario: A lamp bound to no gear is named and a deleted room is not found
    Given virtual lamps 4 to 4 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 4 | 100   | 3     |
      | lamp 1 | 100   | 3     |
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome | why        |
      | lamp 1 | written |            |
      | lamp 4 | skipped | vl_unbound |
    When I note what the lamps were sent
    And I delete room 1
    Then the response status should be 200
    When I POST JSON {"fade_time_ms":2000} to "/api/v1/rooms/1/fade"
    Then the response status should be 404
    When I send a GET request to "/api/v1/rooms/1/fade"
    Then the response status should be 404
    And the lamps should be sent nothing more for 500 ms

  @id:ROOM-136
  Scenario: The page of a lamp without the extended fade time leaves its fade time alone
    Given lamp 2 has no extended fade time
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300} to "/api/v1/adapters/0/physical-devices/1/write-attributes"
    Then the last operation eventually fails
    And the operation error code should be "unsupported_capability"
    And the operation error message should be "no_extended_fade_time"
    And lamp 2 should have been sent no fade
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":0} to "/api/v1/adapters/0/physical-devices/1/write-attributes"
    Then the last operation eventually succeeds
    And the lamps should hold
      | lamp | time | extended | rate |
      | 2    | 0    | none     | 7    |

  @id:ROOM-137
  Scenario: A controller that has stood down writes no fade and says why
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    And this controller has stood down
    When I POST JSON {"fade_time_ms":1000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually fails
    And the operation error message should be "controller_passive"
    And lamp 2 should have been sent no fade

  @id:ROOM-138
  Scenario: A lamp without the extended fade time takes the other values and is told apart
    Given lamp 2 has no extended fade time
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300,"fade_rate":9} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    And the lamps of the room should have been
      | light  | outcome | why                   |
      | lamp 1 | written |                       |
      | lamp 2 | written | no_extended_fade_time |
    And the lamps should hold
      | lamp | time | extended | rate |
      | 1    | 0    | 300      | 9    |
      | 2    | 1400 | none     | 9    |

  @id:ROOM-139
  Scenario: The page of a lamp that keeps its own extended fade time does not call the write done
    Given lamp 2 keeps its own fade
    When I POST JSON {"fade_time_ms":0,"extended_fade_time_ms":300} to "/api/v1/adapters/0/physical-devices/1/write-attributes"
    Then the last operation eventually fails
    And the operation error code should be "verify_failed"
    And the lamps should hold
      | lamp | time | extended | rate |
      | 2    | 1400 | 0        | 7    |
