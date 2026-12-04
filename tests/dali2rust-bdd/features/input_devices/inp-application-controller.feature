@stage-R16
Feature: The application controller built into a Part 103 bus unit is switched from the product

  Background:
    Given the DALI mock transport trace is cleared

  @id:INP-110
  Scenario: Disabling a unit's application controller is written send-twice and proved by its status
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1" declaring capabilities 03 status 08 version 08
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 FE 30" with "00"
    And I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/0/application-controller" and the operation succeeds
    Then the mock transport 24-bit trace should be exactly "01 FE 46, 01 FE 17, 01 FE 17, 01 FE 30"
    When I send a GET request to "/api/v1/adapters/0/input-devices/0"
    Then the JSON pointer "/device_status" should be 0
    And the JSON pointer "/nvm_settling_until_ms" should be greater than 0

  @id:INP-111
  Scenario: Enabling it again is the mirrored pair, and the status carries the bit back
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1" declaring capabilities 03 status 00 version 08
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 FE 30" with "08"
    And I POST JSON {"enabled":true} to "/api/v1/adapters/0/input-devices/0/application-controller" and the operation succeeds
    Then the mock transport 24-bit trace should be exactly "01 FE 46, 01 FE 16, 01 FE 16, 01 FE 30"
    When I send a GET request to "/api/v1/adapters/0/input-devices/0"
    Then the JSON pointer "/device_status" should be 8

  @id:INP-112
  Scenario: A unit that declares no application controller is sent nothing
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1" declaring capabilities 02 status 00 version 08
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/0/application-controller"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "no_application_controller"
    And the mock transport 24-bit trace should be exactly "01 FE 46"

  @id:INP-113
  Scenario: A unit whose status still shows the controller active fails the operation and keeps its record
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1" declaring capabilities 03 status 08 version 08
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/0/application-controller"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "verify_failed"
    When I send a GET request to "/api/v1/adapters/0/input-devices/0"
    Then the JSON pointer "/device_status" should be 8

  @id:INP-114
  Scenario: A unit that stops answering after the pair is told apart from one that refused
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock bus answers 24-bit query "01 FE 46" with "03"
    And I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/0/application-controller"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "verify_unanswered"

  @id:INP-115
  Scenario: The redundancy peer is switched by handover, never by this route
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1" declaring capabilities 03 status 08 version 08
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"peer_device_short_address":0} to "/api/v1/settings/redundancy"
    And the mock transport 24-bit trace is cleared
    And I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/0/application-controller"
    Then the response status should be 409
    And the JSON error should be "redundancy_peer"
    And the mock transport should have sent no 24-bit frames

  @id:INP-116
  Scenario Outline: A body the route cannot honour is refused before the wire
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1" declaring capabilities 03 status 08 version 08
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I POST JSON <body> to "/api/v1/adapters/0/input-devices/0/application-controller"
    Then the response status should be <status>
    And the JSON error should be "<error>"
    And the mock transport should have sent no 24-bit frames

    Examples:
      | body                           | status | error         |
      | {}                             | 400    | missing_enabled |
      | {"enabled":"no"}               | 422    | invalid_value |
      | {"enabled":false,"force":true} | 400    | unknown_field |

  @id:INP-117
  Scenario: An address nothing was scanned at is 404
    When I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/5/application-controller"
    Then the response status should be 404
    And the JSON error should be "input_device_not_found"
