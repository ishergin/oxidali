@stage-R18 @wip
Feature: Buttons with an application controller of their own do not hide a dead primary

  A DB4B button answers YES to the segment-wide question whether an application
  controller is enabled, so a standby has to ask its peer and nobody else.

  @id:RED-039
  Scenario: A standby asks its peer by address and leaves the segment alone
    Given the mock bus answers 24-bit query "7B FE 3D" with "FF"
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0,"peer_device_short_address":61} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the first 3 arbitration probes should eventually be exactly "7B FE 3D, 7B FE 3D, 7B FE 3D"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-040
  Scenario: A standby whose peer dies takes the bus although a button answers the segment
    Given the mock bus answers 24-bit query "7B FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0,"peer_device_short_address":61} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    When the mock bus no longer answers 24-bit query "7B FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    And the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "peer_silent"

  @id:RED-041
  Scenario: An address that never answered does not replace the question to the segment
    Given the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0,"peer_device_short_address":61} to "/api/v1/settings/redundancy"
    Then the first 4 arbitration probes should eventually be exactly "7B FE 3D, FF FE 3D, 7B FE 3D, FF FE 3D"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-042
  Scenario: Armed buttons and no peer address are named as what blocks the takeover
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be "armed_buttons"
    When I PATCH JSON {"peer_device_short_address":61} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null
