@stage-R16
Feature: The product hands a variable under local control back to the bus (IEC 62386-333)

  SET MANUAL CONFIGURATION 103 / 3xx / FEATURE 3xx take DTR0 and are sent twice
  (§11.11); the device keeps DTR0 AND its capability. The write asks the capability,
  refuses a bit the device cannot hold, proves DTR0, sends the pair and reads the
  byte back. Clearing the device's shortAddress bit would unaddress it (§9.4.5.2),
  setting it would move the device to what its own means say (§9.4.3.4); a write that
  changes that bit is refused.

  Background:
    Given the DALI mock transport trace is cleared

  @id:INP-123
  Scenario: Handing every Part 103 variable of an instance back is capability, DTR0 proof, pair and read-back
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    And the mock bus answers 24-bit query "01 20 0E" with "08"
    And the mock bus answers 24-bit query "01 20 0F" with "00"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 20 0C" with "7F"
    And the mock bus answers 24-bit query "01 FE 36" with "00"
    And the mock bus answers 24-bit query "01 20 0E" with "00"
    And I PATCH JSON {"instance_103":0} to "/api/v1/adapters/0/input-devices/0/instances/0/manual-config" and the operation succeeds
    Then the mock transport 24-bit trace should be exactly "01 20 0C, C1 30 00, 01 FE 36, 01 20 00, 01 20 00, 01 20 0E"
    When I send a GET request to "/api/v1/adapters/0/input-devices/0"
    Then the JSON pointer "/instances/0/manual_config/instance_103" should be 0
    And the JSON pointer "/instances/0/manual_config_active" should be false

  @id:INP-124
  Scenario: The 3xx and feature bytes of an instance are written with their own opcodes
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 20 0D" with "0F"
    And the mock bus answers 24-bit query "01 20 09" with "7F"
    And the mock bus answers 24-bit query "01 FE 36" with "00"
    And the mock bus answers 24-bit query "01 20 0F" with "00"
    And the mock bus answers 24-bit query "01 20 0A" with "00"
    And I PATCH JSON {"instance_3xx":0,"feature":0} to "/api/v1/adapters/0/input-devices/0/instances/0/manual-config" and the operation succeeds
    Then the mock transport 24-bit trace should be exactly "01 20 0D, C1 30 00, 01 FE 36, 01 20 01, 01 20 01, 01 20 0F, 01 20 09, C1 30 00, 01 FE 36, 01 20 02, 01 20 02, 01 20 0A"

  @id:INP-125
  Scenario: A bit the device cannot put under local control is refused before the pair
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 20 0C" with "07"
    And I PATCH JSON {"instance_103":8} to "/api/v1/adapters/0/input-devices/0/instances/0/manual-config"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "manual_config_not_supported"
    And the mock transport 24-bit trace should be exactly "01 20 0C"

  @id:INP-126
  Scenario: A byte the device did not take fails the operation, and the record holds what it answered
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    And the mock bus answers 24-bit query "01 20 0E" with "18"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/instances/0/manual_config/instance_103" at "/api/v1/adapters/0/input-devices/0" should eventually be 24
    When the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 20 0C" with "7F"
    And the mock bus answers 24-bit query "01 FE 36" with "00"
    And the mock bus answers 24-bit query "01 20 0E" with "08"
    And I PATCH JSON {"instance_103":0} to "/api/v1/adapters/0/input-devices/0/instances/0/manual-config"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "verify_failed"
    And the mock transport 24-bit trace should be exactly "01 20 0C, C1 30 00, 01 FE 36, 01 20 00, 01 20 00, 01 20 0E"
    And the JSON pointer "/instances/0/manual_config/instance_103" at "/api/v1/adapters/0/input-devices/0" should eventually be 8

  @id:INP-132
  Scenario: The redundancy peer's device variables are not written from this route
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"peer_device_short_address":0} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When the mock transport 24-bit trace is cleared
    And I PATCH JSON {"device":0} to "/api/v1/adapters/0/input-devices/0/manual-config"
    Then the response status should be 409
    And the JSON error should be "conflict"
    And the JSON pointer "/message" should be "redundancy_peer"
    And the mock transport should have sent no 24-bit frames

  @id:INP-127
  Scenario: The device-level byte is written with device feature addressing
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    And the mock bus answers 24-bit query "01 FC 0E" with "07"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 FC 0C" with "1F"
    And the mock bus answers 24-bit query "01 FE 36" with "01"
    And the mock bus answers 24-bit query "01 FC 0E" with "01"
    And I PATCH JSON {"device":1} to "/api/v1/adapters/0/input-devices/0/manual-config" and the operation succeeds
    Then the mock transport 24-bit trace should be exactly "01 FC 0C, 01 FC 0E, C1 30 01, 01 FE 36, 01 FC 00, 01 FC 00, 01 FC 0E"
    When I send a GET request to "/api/v1/adapters/0/input-devices/0"
    Then the JSON pointer "/manual_config/device" should be 1

  @id:INP-128
  Scenario: Handing the short address back would unaddress the device and is refused before the wire's pair
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    And the mock bus answers 24-bit query "01 FC 0E" with "03"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 FC 0C" with "1F"
    And I PATCH JSON {"device":2} to "/api/v1/adapters/0/input-devices/0/manual-config"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "manual_config_would_unaddress"
    And the mock transport 24-bit trace should be exactly "01 FC 0C, 01 FC 0E"

  @id:INP-131
  Scenario: Taking the short address under local control would move the device and is refused as well
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    And the mock bus answers 24-bit query "01 FC 0E" with "02"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And the mock bus answers 24-bit query "01 FC 0C" with "1F"
    And I PATCH JSON {"device":3} to "/api/v1/adapters/0/input-devices/0/manual-config"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "manual_config_would_readdress"
    And the mock transport 24-bit trace should be exactly "01 FC 0C, 01 FC 0E"

  @id:INP-129
  Scenario Outline: A body the route cannot honour is refused before the wire
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I PATCH JSON <body> to "<path>"
    Then the response status should be <status>
    And the JSON error should be "<error>"
    And the mock transport should have sent no 24-bit frames

    Examples:
      | path                                                         | body                 | status | error         |
      | /api/v1/adapters/0/input-devices/0/manual-config             | {}                   | 400    | empty_patch   |
      | /api/v1/adapters/0/input-devices/0/manual-config             | {"device":32}        | 422    | invalid_value |
      | /api/v1/adapters/0/input-devices/0/manual-config             | {"instance_103":0}   | 400    | unknown_field |
      | /api/v1/adapters/0/input-devices/0/instances/0/manual-config | {"instance_103":128} | 422    | invalid_value |
      | /api/v1/adapters/0/input-devices/0/instances/0/manual-config | {"device":0}         | 400    | unknown_field |
      | /api/v1/adapters/0/input-devices/0/instances/0/manual-config | {"feature":"all"}    | 422    | invalid_value |

  @id:INP-130
  Scenario: An instance the device did not declare is 404
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"instance_103":0} to "/api/v1/adapters/0/input-devices/0/instances/7/manual-config"
    Then the response status should be 404
    And the JSON error should be "instance_not_found"
