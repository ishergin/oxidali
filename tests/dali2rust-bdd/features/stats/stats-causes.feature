@stage-R14
Feature: Counter causes
  As an operator reading a counter that moved
  I want the counter split by what caused each count
  So that one number tells me where to look

  @id:STATS-011
  Scenario: Stats causes name every part and publish nothing on the bus
    Given a DALI mock transport with response 200
    When I send a JSON raw command with frame 64766 and expects_backward false
    Then the response status should be 200
    Given I remember the diagnostics bus publish totals
    When I send a GET request to "/api/v1/stats/causes"
    Then the response status should be 200
    And the JSON response should have every stats cause block
    And the diagnostics bus publish totals should be unchanged

  @id:STATS-012
  Scenario: An attribute read with nothing absent is ignored as nothing to project
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a golden attribute-read identity script for short address 0
    And I remember the projector's ignored causes
    When I start an attribute read for adapter 0 physical device 0 with memory_banks "identity"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the projector's ignored events should have grown as nothing to project and not as unresolved
