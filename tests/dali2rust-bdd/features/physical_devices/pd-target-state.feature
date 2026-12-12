@stage-R2
Feature: Physical device direct target state

  @id:PD-040
  Scenario: Direct target state drives brightness, off and cct on the wire
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors
    And the physical device 0 state level should eventually be 180
    Given a power-off target-state script for short address 0
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors
    Given a cct 3000K target-state script for short address 0
    When I PUT JSON {"color_mode":"cct","color_temperature_kelvin":3000} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors

  @id:PD-271
  Scenario: A level of 0 without power is a level, and the gear gets DAPC 0
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a power-off target-state script for short address 0
    When I PUT JSON {"level":0} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors
    And the physical device 0 state level should eventually be 0
    And the physical device 0 state power should eventually be "off"

  @id:PD-266
  Scenario: The target-state answer is stamped with the wall clock
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the JSON pointer "/now_ms" should be greater than 0

  @id:PD-041
  Scenario: Direct target state does not create an operation entry
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the operations list should contain exactly 1 operation

  @id:PD-042
  Scenario: Direct target state rejects runtime observation fields in the body
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I PUT JSON {"status":{"raw":0}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "unsupported_field"
    And the DALI mock transport should have received 0 forward frame
    When I PUT JSON {"waf":{"r":1,"g":2,"b":3}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "unsupported_field"
    And the DALI mock transport should have received 0 forward frame

  @id:PD-157
  Scenario: Colour-only target state preserves the stored runtime level
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the physical device 0 state level should eventually be 180
    Given a cct 3000K target-state script for short address 0
    When I PUT JSON {"color_mode":"cct","color_temperature_kelvin":3000} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors
    And the physical device 0 state level should eventually be 180

  @id:PD-043
  @stage-R3
  Scenario: Direct target state rejects an unsupported color capability
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I PUT JSON {"color_mode":"rgb","rgb":{"r":255,"g":0,"b":0}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "unsupported_capability"
    And the DALI mock transport should have received 0 forward frame

  @id:PD-037
  @stage-R6
  Scenario: color_mode_override unblocks a target state the scan evidence rejected
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PATCH JSON {"color_mode_override":"rgb"} to "/api/v1/adapters/0/physical-devices/0"
    Then the response status should be 200
    Given an rgb target-state script for short address 0
    When I PUT JSON {"color_mode":"rgb","rgb":{"r":255,"g":0,"b":0}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors

  @id:PD-250
  @stage-R3
  Scenario: A mid-tone colour reaches the wire as linear dim levels
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PATCH JSON {"color_mode_override":"rgb"} to "/api/v1/adapters/0/physical-devices/0"
    Then the response status should be 200
    Given a mid-tone rgb target-state script for short address 0
    When I PUT JSON {"color_mode":"rgb","rgb":{"r":255,"g":180,"b":90}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors

  @id:PD-179
  @stage-R3
  Scenario: A six-channel colour is refused on a fixture without the channels
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"color_mode":"rgbwaf","rgbwaf":{"r":254,"g":0,"b":0,"w":0,"a":0,"f":0}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "unsupported_capability"

  @id:PD-180
  @stage-R3
  Scenario: A partial six-channel colour is refused as a bad body, not a bad fixture
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds
    When I PUT JSON {"rgbwaf":{"r":254,"g":0,"b":0}} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "invalid_value"

  @id:PD-276
  Scenario: Target-state at a short address above 63 is an invalid resource id
    When I PUT JSON {"power":"on","level":100} to "/api/v1/adapters/0/physical-devices/64/target-state"
    Then the response status should be 400
    And the JSON error should be "invalid_resource_id"

  @id:PD-303
  Scenario: RECALL MAX LEVEL and RECALL MIN LEVEL take the gear to its own bounds, one frame each
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a common-102 attribute-read script where short address 0 holds min level 40 and max level 200
    When I start an attribute read for adapter 0 physical device 0 with attribute group "common_102" only
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a RECALL MAX LEVEL script for short address 0
    When I PUT JSON {"recall":"max_level"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the response physical device state level should be 200
    And all scripted DALI exchanges should be consumed without errors
    And the DALI mock transport should have received 1 forward frame
    And the physical device 0 state level should eventually be 200
    Given a RECALL MIN LEVEL script for short address 0
    When I PUT JSON {"recall":"min_level"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the response physical device state level should be 40
    And all scripted DALI exchanges should be consumed without errors
    And the DALI mock transport should have received 1 forward frame
    And the physical device 0 state level should eventually be 40

  @id:PD-304
  Scenario: A recall beside a setpoint, or of a preset the route does not name, is refused before the wire
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds
    Given a DALI mock transport with no response
    When I PUT JSON {"recall":"max_level","level":10} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    When I PUT JSON {"recall":"max_level","power":"on"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    When I PUT JSON {"recall":"last_active_level"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "invalid_enum"
    And the DALI mock transport should have received 0 forward frame

  @id:PD-305
  Scenario: A recall of a bound the controller never read lights the lamp and names no level
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds
    Given a successful target-state script for level 150 on short address 0
    When I PUT JSON {"power":"on","level":150} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the physical device 0 state level should eventually be 150
    Given a power-off target-state script for short address 0
    When I PUT JSON {"level":0} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the physical device 0 state power should eventually be "off"
    Given a RECALL MAX LEVEL script for short address 0
    When I PUT JSON {"recall":"max_level"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And all scripted DALI exchanges should be consumed without errors
    And the physical device 0 state power should eventually be "on"
    And the physical device 0 state level should eventually be null

  @id:PD-319
  Scenario Outline: A field of the wrong JSON type is an invalid value, not an absent one
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given the DALI mock transport trace is cleared
    When I PUT JSON <body> to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    And the DALI mock transport should have received 0 forward frame

    Examples:
      | body                                                   |
      | {"color_mode":5}                                       |
      | {"color_temperature_kelvin":"warm"}                    |
      | {"color_mode":"cct","color_temperature_kelvin":"warm"} |
      | {"xy":[0.3,0.3]}                                       |
      | {"rgb":"red"}                                          |
      | {"rgbwaf":5}                                           |
      | {"power":5}                                            |
      | {"level":"5"}                                          |
