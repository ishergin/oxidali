@stage-R18
Feature: A scan recognises a DB4B button by what its memory banks hold

  @id:KEYPAD-001
  Scenario: A scanned button names its product, versions, serial number and port mode
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    When I send a GET request to "/api/v1/adapters/0/input-devices"
    Then the JSON pointer "/input_devices/0/short_address" should be 5
    And the JSON pointer "/input_devices/0/product" should be "db4b"
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/button"
    Then the response status should be 200
    And the JSON pointer "/identity/gtin" should be "4832543907888"
    And the JSON pointer "/identity/serial" should be "DB4B030405060708"
    And the JSON pointer "/identity/firmware" should be "1.2"
    And the JSON pointer "/identity/hardware" should be "4.1"
    And the JSON pointer "/port_mode" should be "four_keys"
    And the JSON pointer "/generation" should be 7

  @id:KEYPAD-002
  Scenario: A panel without the settings bank stays an ordinary input device
    Given an ordinary panel answers at control-device address 5
    And a DB4B button answers at control-device address 6
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/6" should eventually be "db4b"
    When I send a GET request to "/api/v1/adapters/0/input-devices/5"
    Then the JSON pointer "/product" should be null
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/button"
    Then the response status should be 404
    And the JSON error should be "not_a_button"

  @id:KEYPAD-003
  Scenario: A serial number that starts like a button's does not make a button over a foreign settings bank
    Given a panel with a button's serial number and a foreign settings bank answers at control-device address 5
    And a DB4B button answers at control-device address 6
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/6" should eventually be "db4b"
    When I send a GET request to "/api/v1/adapters/0/input-devices/5"
    Then the JSON pointer "/product" should be null
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/button"
    Then the response status should be 404
    And the JSON error should be "not_a_button"

  @id:KEYPAD-004
  Scenario: A restarted controller still knows its buttons without a scan
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    When I restart the host stack
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/button"
    Then the response status should be 200
    And the JSON pointer "/identity/serial" should be "DB4B030405060708"
