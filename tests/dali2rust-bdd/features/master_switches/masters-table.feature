@stage-R20
Feature: Master switches — the list of one switch

  A master switch names rooms, lights and other master switches in the order they
  go out. Every row says how its light goes out, how it comes on and how long the
  next one waits. Saving the list touches no lamp.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 5 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |

  @id:MASTER-001
  Scenario: A saved master switch reads back as it was saved, and nothing goes to the bus
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I note what the lamps were sent
    And I add a master "Floor" of
      | row       | off                  | on           | pause |
      | room 1    | night light for 20 s | as it was    | 0     |
      | lamp 3    | off                  | at 120       | 1500  |
      | group 4   | left alone           | by the table | -     |
      | channel 5 | off                  | left alone   | -     |
    Then the response status should be 200
    And the answer should say {"id":1,"name":"Floor","pause_ms":0,"night":"nowhere","part_of":[],"keys":[]}
    When I change master 1 to {"pause_ms":300,"night":"its_rooms"}
    Then the response status should be 200
    And master 1 should say {"name":"Floor","pause_ms":300,"night":"its_rooms"}
    And master 1 should be made of
      | row       | off                  | on           | pause |
      | room 1    | night light for 20 s | as it was    | 0     |
      | lamp 3    | off                  | at 120       | 1500  |
      | group 4   | left alone           | by the table | -     |
      | channel 5 | off                  | left alone   | -     |
    And the masters should be "1 Floor"
    And the lamps should be sent nothing more for 300 ms

  @id:MASTER-002
  Scenario Outline: A field a master switch cannot have is named and nothing is saved
    When I add a master "Floor" of room 1 with <fields>
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"<field>"}
    And the masters should be ""

    Examples:
      | fields                                                                                                                          | field           |
      | {"name":""}                                                                                                                     | name            |
      | {"pause_ms":60100}                                                                                                              | pause_ms        |
      | {"pause_ms":150}                                                                                                                | pause_ms        |
      | {"night":"tomorrow"}                                                                                                            | night           |
      | {"rows":[]}                                                                                                                     | rows            |
      | {"rows":[{"target":{"scope":"room","id":1},"off":{"kind":"off"},"on":{"kind":"by_the_table"},"pause_ms":60100}]}                | rows[0].pause_ms |
      | {"rows":[{"target":{"scope":"room","id":1},"off":{"kind":"off"},"on":{"kind":"at_level","level":90},"pause_ms":null}]}          | rows[0].on      |
      | {"rows":[{"target":{"scope":"room","id":1},"off":{"kind":"night_light_first","seconds":601},"on":{"kind":"by_the_table"},"pause_ms":null}]} | rows[0].off |
      | {"rows":[{"target":{"scope":"virtual_lamp","adapter_id":0,"id":3},"off":{"kind":"night_light_first","seconds":20},"on":{"kind":"by_the_table"},"pause_ms":null}]} | rows[0].off |
      | {"rows":[{"target":{"scope":"broadcast","adapter_id":0},"off":{"kind":"off"},"on":{"kind":"by_the_table"},"pause_ms":null}]}    | rows[0].target  |

  @id:MASTER-003
  Scenario: The row after the last one of a list is refused
    When I add a master "Floor" of 16 channels from 0
    Then the response status should be 200
    When I add a master "Attic" of 17 channels from 20
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"rows"}
    And the masters should be "1 Floor"

  @id:MASTER-004
  Scenario: A light stands in a list once, and the refusal names it with its row and its list
    When I add a master "Floor" of
      | row    |
      | room 1 |
      | lamp 3 |
      | lamp 1 |
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"master_light_twice","field":"rows[2].target","master_id":null,"light":{"scope":"virtual_lamp","adapter_id":0,"id":1}}
    Given adapter 0 desired membership includes virtual lamp 4 in group 2
    When I add a master "Floor" of
      | row     |
      | lamp 4  |
      | group 2 |
    Then the response status should be 409
    And the answer should say {"message":"master_light_twice","field":"rows[1].target","light":{"scope":"virtual_lamp","adapter_id":0,"id":4}}
    When I add a master "Floor" of
      | row    |
      | room 1 |
      | room 1 |
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"rows[1].target"}
    And the masters should be ""

  @id:MASTER-005
  Scenario: A list that breaks another one it stands in is refused with the number of that one
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And master 2 "House" is
      | row      |
      | master 1 |
      | room 2   |
    When I make master 1 of
      | row    |
      | room 1 |
      | room 2 |
    Then the response status should be 409
    And the answer should say {"message":"master_light_twice","field":"rows[1].target","master_id":2,"light":{"scope":"virtual_lamp","adapter_id":0,"id":2}}
    And master 1 should be made of
      | row    |
      | room 1 |

  @id:MASTER-006
  Scenario: Master switches stand in one another one deep, and never in themselves
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And master 2 "House" is
      | row      |
      | master 1 |
    Then master 1 should say {"part_of":[2]}
    And master 2 should say {"part_of":[]}
    When I add a master "Street" of
      | row      |
      | room 2   |
      | master 2 |
    Then the response status should be 409
    And the answer should say {"message":"master_holds_masters","field":"rows[1].target"}
    When I make master 2 of
      | row      |
      | master 1 |
      | master 2 |
    Then the response status should be 409
    And the answer should say {"message":"master_holds_masters","field":"rows[1].target"}
    Given master 3 "Yard" is
      | row    |
      | room 2 |
    When I make master 1 of
      | row      |
      | master 3 |
    Then the response status should be 409
    And the answer should say {"message":"master_is_a_part","field":"rows[0].target","master_id":2}
    When I add a master "Street" of
      | row      |
      | master 3 |
      | master 7 |
    Then the response status should be 422
    And the answer should say {"message":"master_row_unknown","field":"rows[1].target"}

  @id:MASTER-007
  Scenario: A master switch that stands in another one is deleted after it is taken out of there
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And master 2 "House" is
      | row      |
      | master 1 |
      | room 2   |
    When I delete master 1
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"master_is_held","master_id":2}
    And the masters should be "1 Floor, 2 House"
    When I make master 2 of
      | row    |
      | room 2 |
    And I delete master 1
    Then the response status should be 200
    And the masters should be "2 House"
    When I add a master "Yard" of
      | row    |
      | lamp 3 |
    Then the answer should say {"id":1,"name":"Yard"}

  @id:MASTER-008
  Scenario: The master switch and the row after the last ones are refused with the limit
    Given there are 3 masters, each full of channels
    When I add a master "Eight rows" of 8 channels from 48
    And I add a master "Seven rows" of 7 channels from 56
    Then the response status should be 200
    When I add a master "Two rows" of
      | row    |
      | room 1 |
      | room 2 |
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"master_rows_limit_reached","limit":64}
    When I add a master "One row" of
      | row    |
      | room 1 |
    Then the response status should be 200
    When I send a GET request to "/api/v1/master-switches"
    Then the answer should say {"limits":{"master_switches":8,"rows":16,"rows_of_all":64}}

  @id:MASTER-009
  Scenario: The ninth master switch is refused with the limit
    Given the masters "A, B, C, D, E, F, G, H" of room 1 are there
    When I add a master "I" of
      | row    |
      | room 1 |
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"masters_limit_reached","limit":8}
    When I delete master 5
    And I add a master "I" of
      | row    |
      | room 1 |
    Then the response status should be 200
    And the answer should say {"id":5,"name":"I"}

  @id:MASTER-010
  Scenario: A name belongs to one master switch, and the second of two screens is told that it saw an old one
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    When I add a master "Floor" of
      | row    |
      | room 2 |
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"master_name_taken","field":"name","master_id":1}
    When another screen opens master 1
    And I change master 1 to {"pause_ms":500}
    Then the response status should be 200
    When the other screen changes that master to {"name":"Ground"}
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"master_stale_revision"}
    When the other screen deletes that master
    Then the response status should be 409
    And the answer should say {"message":"master_stale_revision"}
    And master 1 should say {"name":"Floor","pause_ms":500}
    When another screen opens master 1
    And I delete master 1
    And the other screen changes that master to {"name":"Ground"}
    Then the response status should be 404
    And the masters should be ""

  @id:MASTER-011
  Scenario: A request that names no master switch or leaves something unsaid is refused
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    When I send a GET request to "/api/v1/master-switches/9"
    Then the response status should be 400
    And the JSON error should be "invalid_resource_id"
    When I send a GET request to "/api/v1/master-switches/2"
    Then the response status should be 404
    And the JSON error should be "not_found"
    When I turn master 2: off
    Then the response status should be 404
    When I turn master 1: dim
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"verb"}
    When I POST JSON {"name":"Yard","rows":[]} to "/api/v1/master-switches"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"pause_ms"}
    When I POST JSON {"name":"Yard","revision":1,"pause_ms":0,"night":"nowhere","rows":[]} to "/api/v1/master-switches"
    Then the response status should be 400
    And the JSON error should be "unknown_field"
    When I DELETE JSON {} to "/api/v1/master-switches/1"
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"revision"}
    And the masters should be "1 Floor"

  @id:MASTER-012
  Scenario: A room that is deleted leaves the lists, and a lamp that is gone is marked in its row
    Given master 1 "Floor" is
      | row    |
      | room 1 |
      | lamp 3 |
      | room 2 |
    When I delete room 2
    Then the response status should be 200
    And master 1 should be made of
      | row    |
      | room 1 |
      | lamp 3 |
    When I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/3"
    And I send a GET request to "/api/v1/master-switches/1"
    Then the JSON pointer "/rows/1/missing" should be true
    And the JSON pointer "/rows/0/missing" should be false
    When I change master 1 to {"name":"Ground"}
    Then the response status should be 200
    And the masters should be "1 Ground"

  @id:MASTER-016
  Scenario: A list whose only room is deleted stays empty, and it is renamed and filled again
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And master 2 "House" is
      | row      |
      | master 1 |
      | room 2   |
    When I delete room 1
    Then the response status should be 200
    And the masters should be "1 Floor, 2 House"
    And master 1 should say {"rows":[],"part_of":[2]}
    When I change master 1 to {"name":"Ground"}
    Then the response status should be 200
    And master 1 should say {"name":"Ground","rows":[]}
    When I make master 1 of
      | row    |
      | lamp 3 |
    Then the response status should be 200
    When I change master 1 to {"rows":[]}
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"rows"}
    And master 1 should be made of
      | row    |
      | lamp 3 |

  @id:MASTER-017
  Scenario: A part of two lists names them both, and what breaks the second one is refused with its number
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And master 2 "House" is
      | row      |
      | master 1 |
      | room 2   |
    And master 3 "Evening" is
      | row      |
      | master 1 |
      | lamp 3   |
    Then master 1 should say {"part_of":[2,3]}
    When I make master 1 of
      | row    |
      | room 1 |
      | lamp 3 |
    Then the response status should be 409
    And the answer should say {"message":"master_light_twice","field":"rows[1].target","master_id":3,"light":{"scope":"virtual_lamp","adapter_id":0,"id":3}}
    And master 1 should be made of
      | row    |
      | room 1 |

  @id:MASTER-018
  Scenario: A light that a change of its group put twice into a list does not keep the list from being changed
    Given master 1 "Floor" is
      | row     |
      | lamp 4  |
      | group 2 |
      | room 1  |
    When adapter 0 desired membership includes virtual lamp 4 in group 2
    And I make master 1 of
      | row     |
      | group 2 |
      | room 1  |
      | lamp 4  |
    Then the response status should be 200
    When I make master 1 of
      | row     |
      | group 2 |
      | room 1  |
      | lamp 4  |
      | lamp 1  |
    Then the response status should be 409
    And the answer should say {"message":"master_light_twice","field":"rows[3].target","light":{"scope":"virtual_lamp","adapter_id":0,"id":1}}
