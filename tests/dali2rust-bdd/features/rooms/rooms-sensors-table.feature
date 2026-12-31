@stage-R20
Feature: Rooms — what a room keeps of its sensors

  A room names its motion sensors, an MQTT topic or an input device of the
  line, and says in which column they light it and how long it burns without
  people. All of it is a part of the room: one save, one revision, one slice.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 3 exist
    And motion sensors 5 and 6 are on the line
    And the input devices of the line are found
    And the sun is up from six to six at home
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |

  @id:ROOM-160
  Scenario: The sensors of a room and what they do are saved with the room
    When I change room 1 to {"sensors":[{"source":"mqtt","topic":"zigbee2mqtt/hall","key":"occupancy","somebody":"true","nobody":"false"},{"source":"mqtt","topic":"hall/motion","key":null,"somebody":"ON","nobody":null},{"source":"dali","adapter_id":0,"short_address":5,"instance":0}],"by_sensor":{"usual":"always","night":"leave_to_key","usual_hold_s":900,"night_hold_s":60,"half_light_s":0}}
    Then the response status should be 200
    And room 1 should say {"sensors":[{"source":"mqtt","topic":"zigbee2mqtt/hall","key":"occupancy","somebody":"true","nobody":"false"},{"source":"mqtt","topic":"hall/motion","key":null,"somebody":"ON","nobody":null},{"source":"dali","adapter_id":0,"short_address":5,"instance":0}]}
    And room 1 should say {"by_sensor":{"usual":"always","night":"leave_to_key","usual_hold_s":900,"night_hold_s":60,"half_light_s":0}}
    When I change room 1 to {"sensors":[]}
    Then the response status should be 200
    And room 1 should say {"sensors":[],"by_sensor":{"usual":"after_sunset","night":"always","usual_hold_s":1800,"night_hold_s":120,"half_light_s":10}}

  @id:ROOM-161
  Scenario: A room without sensors tells what its first sensor would do
    Then room 1 should say {"sensors":[],"by_sensor":{"usual":"after_sunset","night":"always","usual_hold_s":1800,"night_hold_s":120,"half_light_s":10}}
    When I change room 1 to {"night":{"begins":"by_itself","key":null,"hours":null,"dark_minutes":null,"takes_along":[]}}
    Then room 1 should say {"by_sensor":{"usual":"leave_to_key","night":"leave_to_key","usual_hold_s":1800,"night_hold_s":120,"half_light_s":10}}
    When I PUT room 1 with {"sensors":[{"source":"dali","adapter_id":0,"short_address":5,"instance":0}]} and without "by_sensor"
    Then the response status should be 200
    And room 1 should say {"by_sensor":{"usual":"leave_to_key","night":"leave_to_key","usual_hold_s":1800,"night_hold_s":120,"half_light_s":10}}

  @id:ROOM-162
  Scenario: A save that says nothing of the sensors leaves them as they are
    Given room 1 has a sensor on the topic "hall/motion"
    And I change room 1 to {"by_sensor":{"usual":"always","night":"always","usual_hold_s":600,"night_hold_s":30,"half_light_s":5}}
    When I PUT room 1 with {"name":"Corridor"} and without "sensors, by_sensor"
    Then the response status should be 200
    And room 1 should say {"name":"Corridor","sensors":[{"source":"mqtt","topic":"hall/motion","key":null,"somebody":"ON","nobody":"OFF"}]}
    And room 1 should say {"by_sensor":{"usual":"always","night":"always","usual_hold_s":600,"night_hold_s":30,"half_light_s":5}}
    When I PUT room 1 with {"by_sensor":{"usual":"after_sunset","night":"always","usual_hold_s":300,"night_hold_s":30,"half_light_s":5}} and without "sensors"
    Then the response status should be 200
    And room 1 should say {"sensors":[{"source":"mqtt","topic":"hall/motion","key":null,"somebody":"ON","nobody":"OFF"}]}
    And room 1 should say {"by_sensor":{"usual":"after_sunset","night":"always","usual_hold_s":300,"night_hold_s":30,"half_light_s":5}}

  @id:ROOM-163
  Scenario Outline: A sensor that cannot be is refused by the field that is wrong
    Given room 1 has a sensor on the topic "hall/motion"
    When I change room 1 to <change>
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"<field>"}
    And room 1 should say {"sensors":[{"source":"mqtt","topic":"hall/motion","key":null,"somebody":"ON","nobody":"OFF"}]}

    Examples:
      | change                                                                                                                                              | field                   |
      | {"sensors":[{"source":"mqtt","topic":"hall/+/motion","key":null,"somebody":"ON","nobody":"OFF"}]}                                                    | sensors[0].topic        |
      | {"sensors":[{"source":"mqtt","topic":"hall/#","key":null,"somebody":"ON","nobody":"OFF"}]}                                                           | sensors[0].topic        |
      | {"sensors":[{"source":"mqtt","topic":"","key":null,"somebody":"ON","nobody":"OFF"}]}                                                                 | sensors[0].topic        |
      | {"sensors":[{"source":"mqtt","topic":"a","key":"","somebody":"ON","nobody":"OFF"}]}                                                                  | sensors[0].key          |
      | {"sensors":[{"source":"mqtt","topic":"a","key":null,"somebody":"","nobody":"OFF"}]}                                                                  | sensors[0].somebody     |
      | {"sensors":[{"source":"mqtt","topic":"a","key":null,"somebody":"ON","nobody":"ON"}]}                                                                 | sensors[0].nobody       |
      | {"sensors":[{"source":"mqtt","topic":"a","key":null,"somebody":"ON"}]}                                                                               | sensors[0].nobody       |
      | {"sensors":[{"source":"zigbee","topic":"a"}]}                                                                                                        | sensors[0].source       |
      | {"sensors":[{"source":"dali","adapter_id":0,"short_address":64,"instance":1}]}                                                                       | sensors[0].short_address |
      | {"sensors":[{"source":"dali","adapter_id":0,"short_address":5,"instance":32}]}                                                                       | sensors[0].instance     |
      | {"sensors":[{"source":"dali","adapter_id":0,"short_address":5,"instance":0},{"source":"dali","adapter_id":0,"short_address":5,"instance":0}]}        | sensors[1]              |
      | {"by_sensor":{"usual":"at_noon","night":"always","usual_hold_s":1800,"night_hold_s":120,"half_light_s":10}}                                          | by_sensor.usual         |
      | {"by_sensor":{"usual":"always","night":"after_sunset","usual_hold_s":1800,"night_hold_s":120,"half_light_s":10}}                                     | by_sensor.night         |
      | {"by_sensor":{"usual":"always","night":"always","usual_hold_s":9,"night_hold_s":120,"half_light_s":10}}                                              | by_sensor.usual_hold_s  |
      | {"by_sensor":{"usual":"always","night":"always","usual_hold_s":1800,"night_hold_s":14401,"half_light_s":10}}                                         | by_sensor.night_hold_s  |
      | {"by_sensor":{"usual":"always","night":"always","usual_hold_s":1800,"night_hold_s":120,"half_light_s":61}}                                           | by_sensor.half_light_s  |

  @id:ROOM-164
  Scenario: A fifth sensor in a room and a topic that is too long are refused
    When I give room 1 5 sensors
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"sensors"}
    When I give room 1 a sensor on a topic of 97 bytes
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","field":"sensors[0].topic"}
    When I give room 1 a sensor on a topic of 96 bytes
    Then the response status should be 200
    When I give room 1 4 sensors
    Then the response status should be 200

  @id:ROOM-165
  Scenario: The house follows sixteen MQTT sensors and refuses one more
    Given there are 4 more rooms with 4 sensors each
    When I change room 1 to {"sensors":[{"source":"dali","adapter_id":0,"short_address":5,"instance":0}]}
    Then the response status should be 200
    When I change room 1 to {"sensors":[{"source":"mqtt","topic":"one/more","key":null,"somebody":"ON","nobody":"OFF"}]}
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"room_sensors_limit_reached","limit":16}
    And room 1 should say {"sensors":[{"source":"dali","adapter_id":0,"short_address":5,"instance":0}]}
    When I send a GET request to "/api/v1/rooms"
    Then the JSON pointer "/limits/mqtt_sensors" should be 16

  @id:ROOM-166
  Scenario: The sensors are exported and come back by an import
    Given room 1 has a sensor on the topic "hall/motion"
    And I change room 1 to {"by_sensor":{"usual":"always","night":"leave_to_key","usual_hold_s":600,"night_hold_s":30,"half_light_s":5}}
    When I export "/api/v1/config/slices/rooms" and keep the body
    And I change room 1 to {"sensors":[]}
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the last operation eventually succeeds
    And room 1 should say {"sensors":[{"source":"mqtt","topic":"hall/motion","key":null,"somebody":"ON","nobody":"OFF"}]}
    And room 1 should say {"by_sensor":{"usual":"always","night":"leave_to_key","usual_hold_s":600,"night_hold_s":30,"half_light_s":5}}
