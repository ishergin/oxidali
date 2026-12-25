@stage-R5
Feature: Group target state

  @id:GRP-070
  Scenario: Group target state sends a group-addressed DAPC request
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    When I PUT JSON {"power":"on","level":200} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 202
    And the DALI mock transport should have sent group 7 direct arc level 200

  @id:GRP-072
  Scenario: Unsupported group color mode is rejected before DALI
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    When I PUT JSON {"color_mode":"xy","xy":{"x":4660,"y":22136}} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 422
    And the JSON error should be "unsupported_capability"
    And the DALI mock transport should have received 0 forward frame

  @id:GRP-073
  Scenario: A group nobody has classified yet is not refused its colour
    Given adapter 0 has a discovered and bound virtual lamp 1 with no confirmed colour
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    When I PUT JSON {"power":"on","level":200,"color_mode":"cct","color_temperature_kelvin":3000} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 202
    And the DALI mock transport should have sent forward frame 0xA34D
    And the DALI mock transport should have sent forward frame 0xC301
    And the DALI mock transport should have sent forward frame 0x8FE7

  @id:GRP-078
  Scenario: A group recall is one group-addressed RECALL MAX LEVEL
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    When I PUT JSON {"recall":"max_level"} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 202
    And the DALI mock transport should have sent forward frame 0x8F05
    And the DALI mock transport should have received 1 forward frame

  @id:GRP-079 @stage-I6
  Scenario Outline: A relative verb on a group is its one group-addressed command
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    When I PUT JSON {"dim":"<dim>"} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 202
    And the DALI mock transport forward trace should eventually be exactly "<trace>"

    Examples:
      | dim               | trace |
      | up                | 8F01  |
      | down              | 8F02  |
      | step_up           | 8F03  |
      | step_down         | 8F04  |
      | on_and_step_up    | 8F08  |
      | step_down_and_off | 8F07  |
      | stop_fade         | 8EFF  |

  @id:GRP-080 @stage-I6
  Scenario Outline: A group refuses a relative verb it cannot read, or one mixed with a setpoint, before DALI
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a DALI mock transport with no response
    When I PUT JSON <body> to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 422
    And the JSON error should be "<error>"
    And the DALI mock transport should have received 0 forward frame

    Examples:
      | body                              | error         |
      | {"dim":"sideways"}                | invalid_enum  |
      | {"dim":7}                         | invalid_value |
      | {"dim":"up","power":"on"}         | invalid_value |
      | {"dim":"up","recall":"max_level"} | invalid_value |

  @id:GRP-083
  Scenario: A group command during a scan answers 504 when the scan outlasts the confirmation, and still reaches the wire
    Given a golden control-gear discovery script for short address 0
    And the DALI transport parks the next exchange for 2500 milliseconds
    When I start a discovery run for adapter 0
    Then the response status should be 202
    When I PUT JSON {"power":"on","level":190} to "/api/v1/adapters/0/groups/7/target-state"
    Then the response status should be 504
    And the response body should contain "confirmation_timeout"
    And the level 190 for group 7 should eventually reach the wire
