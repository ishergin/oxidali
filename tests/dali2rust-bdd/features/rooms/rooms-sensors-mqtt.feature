@stage-R20
Feature: Rooms — a sensor that speaks through the MQTT broker

  A sensor is a topic and the words for somebody and nobody, the whole message
  or a key of a JSON one. A message the broker keeps tells how things are and
  lights nothing. A broker that is gone leaves the light as it is.
  Lamp 1 answers at short address 0, so 0064 is lamp 1 lit at 100.

  Background:
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 21:00 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:ROOM-190
  Scenario Outline: A word, a number and a key of a JSON message light and put out the room alike
    Given room 1 listens to the topic "hall/motion" <by>
    When the topic "hall/motion" says <somebody>
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When the topic "hall/motion" says <nobody>
    Then the sensors of room 1 should soon have told "nobody"
    When 1800 s pass
    Then the lamps should be told "0000" and nothing more

    Examples:
      | by                                       | somebody                         | nobody                            |
      | for ON and OFF                           | ON                               | OFF                               |
      | for 1 and 0                              | 1                                | 0                                 |
      | by the key "occupancy" for true and false | {"battery":97,"occupancy":true}  | {"battery":97,"occupancy":false}  |
      | by the key "presence" for home and away  | {"presence":"home"}              | {"presence":"away"}               |

  @id:ROOM-219
  Scenario: Somebody taken back in the same moment still lights the room
    Given room 1 listens to the topic "hall/motion" for ON and OFF
    When the topic "hall/motion" says OFF
    And the topic "hall/motion" says ON
    And the topic "hall/motion" says OFF
    Then the lamps should be told "0064" and nothing more
    And the sensors of room 1 should soon have told "nobody"

  @id:ROOM-191
  Scenario: A lost broker puts nothing out and the keys go on working
    Given room 1 listens to the topic "hall/motion" for ON and OFF
    When the topic "hall/motion" says ON
    Then the lamps should be told "0064" and nothing more
    When the topic "hall/motion" says OFF
    Then the sensors of room 1 should soon have told "nobody"
    Given the DALI mock transport trace is cleared
    When the MQTT broker drops the session and refuses new ones
    Then the sensors of room 1 should soon have told "unknown"
    When 3600 s pass
    Then no lamp should be spoken to for 1500 ms
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-192
  Scenario: A message the broker keeps tells who is there and lights nothing
    Given the broker keeps ON on the topic "hall/motion"
    And room 1 listens to the topic "hall/motion" for ON and OFF
    Then the sensors of room 1 should soon have told "somebody"
    And no lamp should be spoken to for 1500 ms

  @id:ROOM-193
  Scenario: A broker that comes back tells who left meanwhile, and the time is counted from then
    Given room 1 listens to the topic "hall/motion" for ON and OFF
    When the topic "hall/motion" says ON
    Then the lamps should be told "0064" and nothing more
    Given the broker keeps OFF on the topic "hall/motion"
    And the DALI mock transport trace is cleared
    When the MQTT broker drops the session and refuses new ones
    Then the sensors of room 1 should soon have told "unknown"
    When 3600 s pass
    And the MQTT broker accepts sessions again
    Then the sensors of room 1 should soon have told "nobody"
    When 1740 s pass
    Then no lamp should be spoken to for 1500 ms
    When 60 s pass
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-194
  Scenario: A message that is neither word changes nothing and is shown
    Given room 1 listens to the topic "hall/motion" by the key "occupancy" for true and false
    When the topic "hall/motion" says {"occupancy":false}
    Then the sensors of room 1 should soon have told "nobody"
    When the topic "hall/motion" says {"occupancy":"maybe"}
    Then the first sensor of room 1 should have said maybe
    And the trouble of the first sensor of room 1 should be "neither_word"
    And the sensors of room 1 should have told "nobody"
    And no lamp should be spoken to for 1500 ms

  @id:ROOM-189
  Scenario Outline: A message without the key is shown until the sensor says its first word
    Given room 1 listens to the topic "hall/motion" by the key "occupancy" for true and false
    When the topic "hall/motion" says <message>
    Then the first sensor of room 1 should have said <message>
    And the trouble of the first sensor of room 1 should be "no_such_key"
    When the topic "hall/motion" says {"occupancy":true}
    Then the lamps should be told "0064" and nothing more
    And the first sensor of room 1 should have said true
    And the trouble of the first sensor of room 1 should be "none"
    When the topic "hall/motion" says <message>
    And the topic "hall/motion" says {"occupancy":false}
    Then the sensors of room 1 should soon have told "nobody"
    And the trouble of the first sensor of room 1 should be "none"

    Examples:
      | message         |
      | {"battery":97}  |
      | {"occupancy":tr |

  @id:ROOM-199
  Scenario: A message too long for the controller is named, and the next one is heard
    Given room 1 listens to the topic "hall/motion" by the key "occupancy" for true and false
    When the topic "hall/motion" says {"occupancy":true} after 1100 spaces
    Then the trouble of the first sensor of room 1 should be "too_long"
    And no lamp should be spoken to for 1500 ms
    When the topic "hall/motion" says {"occupancy":true} after 900 spaces
    Then the lamps should be told "0064" and nothing more
    And the trouble of the first sensor of room 1 should be "none"

  @id:ROOM-195
  Scenario: A sensor that never says nobody keeps the light for the whole time from its last word
    Given room 1 listens to the topic "hall/pir" for motion
    When the topic "hall/pir" says motion
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When 1200 s pass
    And the topic "hall/pir" says seen
    Then the first sensor of room 1 should have said seen
    When the topic "hall/pir" says motion
    Then the first sensor of room 1 should have said motion
    When 1740 s pass
    Then no lamp should be spoken to for 1500 ms
    When 60 s pass
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-209
  Scenario: A sensor that never says nobody brings the light back from its half
    Given room 1 listens to the topic "hall/pir" for motion
    And room 1 does by its sensors {"usual":"always","night":"always","half_light_s":20}
    When the topic "hall/pir" says motion
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When 1800 s pass
    Then the lamps should be told "004B" and nothing more
    Given the DALI mock transport trace is cleared
    When the topic "hall/pir" says motion
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When 1740 s pass
    Then no lamp should be spoken to for 1500 ms
    When 60 s pass
    Then the lamps should be told "004B" and nothing more

  @id:ROOM-196
  Scenario: One topic serves two rooms and a rule
    Given room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 60    | 2     |
    And room 1 listens to the topic "hall/motion" for ON and OFF
    And room 2 listens to the topic "hall/motion" for ON and OFF
    When I PUT JSON {"base_revision":0,"source":"rule \"scene\" {\n  when mqtt \"hall/motion\" is \"ON\"\n  do lamp(3).level(40)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the topic "hall/motion" says ON
    Then the lamps should end on "0064, 023C, 0428"

  @id:ROOM-197
  Scenario Outline: A topic the controller or its cluster speaks on is refused as a sensor
    When I change room 1 to {"sensors":[{"source":"mqtt","topic":"<topic>","key":"state","somebody":"ON","nobody":"OFF"}]}
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","message":"room_sensor_topic_is_ours","field":"sensors[0].topic"}
    And the MQTT broker should never have received a subscription to "<topic>"

    Examples:
      | topic                                 |
      | dali/ctl1/a0/vl/1/state               |
      | dali/dali-cluster-1a2b3c4d/ch/3/state |

  @id:ROOM-198
  Scenario: A sensor of the line and one of the broker make one empty room
    Given motion sensors 6 and 7 are on the line
    And the input devices of the line are found
    And room 1 listens to motion sensor 6
    And room 1 listens to the topic "hall/motion" for ON and OFF
    When sensor 6 sees somebody
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And the topic "hall/motion" says ON
    Then the sensors of room 1 should soon have told "nobody, somebody"
    When 3600 s pass
    Then no lamp should be spoken to for 1500 ms
    When the topic "hall/motion" says OFF
    Then the sensors of room 1 should soon have told "nobody, nobody"
    When 1800 s pass
    Then the lamps should be told "0000" and nothing more
