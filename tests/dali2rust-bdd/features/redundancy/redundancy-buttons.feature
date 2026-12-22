@stage-R18 @wip
Feature: Buttons with an application controller of their own do not hide a dead primary

  A DB4B button answers YES to the segment-wide question whether an application
  controller is enabled. So a standby asks the device group that holds only
  controllers, the one the buttons ask at a press, and no address is set by hand.

  @id:RED-039
  Scenario: A standby asks the controllers' group and leaves the segment alone
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the first 3 arbitration probes should eventually be exactly "BF FE 3D, BF FE 3D, BF FE 3D"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-040
  Scenario: A standby whose peer dies takes the bus although a button answers the segment
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    When the mock bus no longer answers 24-bit query "BF FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    And the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "peer_silent"

  @id:RED-041
  Scenario: A group that never answered does not replace the question to the segment
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the first 4 arbitration probes should eventually be exactly "BF FE 3D, FF FE 3D, BF FE 3D, FF FE 3D"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-042
  Scenario: Buttons are named as what blocks the takeover until the group has answered
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be "armed_buttons"
    When the mock bus answers 24-bit query "BF FE 3D" with "FF"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null
