@stage-R18
Feature: Buttons with an application controller of their own do not hide a dead primary

  A DB4B button answers YES to the segment-wide question whether an application
  controller is enabled. So a standby asks the device group that holds only
  controllers, the one the buttons ask at a press, and no address is set by hand.
  Until that group has answered once, its silence proves nothing, and the question
  to the whole segment follows it and decides.

  @id:RED-039
  Scenario: A standby asks the controllers' group and leaves the segment alone
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the first 3 arbitration probes should eventually be exactly "BF FE 3D, BF FE 3D, BF FE 3D"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-040
  Scenario: A standby whose peer dies takes the bus although a button answers the segment, and gives it back
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    And the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "true"
    When the mock bus no longer answers 24-bit query "BF FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    And the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "peer_silent"
    When the mock bus answers 24-bit query "BF FE 3D" with "FF"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    And the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "peer_answered"

  @id:RED-041
  Scenario: A group that never answered does not replace the question to the segment
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the first 4 arbitration probes should eventually be exactly "BF FE 3D, FF FE 3D, BF FE 3D, FF FE 3D"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-042
  Scenario: Buttons are named as what blocks the takeover until the group has answered
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be "armed_buttons"
    And the JSON pointer "/armed_buttons/0" at "/api/v1/redundancy" should eventually be 5
    And the JSON pointer "/controllers_group" at "/api/v1/redundancy" should eventually be 31
    When I PATCH JSON {"enabled":false} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null
    When I PATCH JSON {"enabled":true} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be "armed_buttons"
    When the mock bus answers 24-bit query "BF FE 3D" with "FF"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null

  @id:RED-043
  Scenario: A new number of the group has to answer before the segment is left alone
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I export "/api/v1/config/slices/buttons" once it is stored and keep the body
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "true"
    When I PUT the kept buttons to "/api/v1/config/slices/buttons" with controllers' group 30
    Then the JSON pointer "/controllers_group" at "/api/v1/redundancy" should eventually be 30
    And the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "false"
    And the arbitration probe "BD FE 3D" should eventually be followed by "FF FE 3D"
    And the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be "armed_buttons"

  @id:RED-044
  Scenario: Without a known group a standby asks the whole segment
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the first 3 arbitration probes should eventually be exactly "FF FE 3D, FF FE 3D, FF FE 3D"
    And the JSON pointer "/controllers_group" at "/api/v1/redundancy" should eventually be null
    And the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null

  @id:RED-045
  Scenario: Switching the button watch off does not change whom a standby asks
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"button_watch":false} to "/api/v1/settings/poller"
    Then the response status should be 200
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the first 3 arbitration probes should eventually be exactly "BF FE 3D, BF FE 3D, BF FE 3D"

  @id:RED-046
  Scenario: A restarted standby still trusts a group that has answered
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":1500} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "true"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    When I restart the host stack
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    And the mock bus no longer answers 24-bit query "BF FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    And the first 2 arbitration probes should eventually be exactly "BF FE 3D, BF FE 3D"

  @id:RED-047
  Scenario: A silent segment gives the bus to a standby whose group never answered
    Given a DB4B button with its application controller disabled answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    Given this controller has stood down
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    And the first 4 arbitration probes should eventually be exactly "BF FE 3D, FF FE 3D, BF FE 3D, FF FE 3D"
    And the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "false"
    And the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null

  @id:RED-048
  Scenario: A standby given the bus by a planned switchover keeps it although a button answers the segment
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    And the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "true"
    When the mock bus no longer answers 24-bit query "BF FE 3D"
    And a 24-bit frame FF FE 16 is observed on the bus
    And a 24-bit frame FF FE 16 is observed on the bus
    Then the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "handover"
    And the JSON pointer "/probes/unowned" at "/api/v1/redundancy" should eventually be greater than 4
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    And the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "handover"

  @id:RED-049
  Scenario: A planned switchover with a button on the bus names the peer by its address
    Given a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "7B FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"primary","boot_listen_ms":0,"peer_device_short_address":61} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "boot"
    When I send a POST request to "/api/v1/redundancy/switchover" with empty body
    Then the response status should be 200
    And the first 1 arbitration probes should eventually be exactly "7B FE 3D"
    And the JSON pointer "/transitions/0/reason" at "/api/v1/redundancy" should eventually be "handover"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-050
  Scenario: A primary whose group gets another number stays in the group its standby still asks
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/device_groups/0" at "/api/v1/settings/dali" should eventually be 31
    When I export "/api/v1/config/slices/buttons" once it is stored and keep the body
    And I PATCH JSON {"enabled":true,"role":"primary","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    When I PUT the kept buttons to "/api/v1/config/slices/buttons" with controllers' group 30
    Then the JSON pointer "/controllers_group" at "/api/v1/redundancy" should eventually be 30
    And the JSON pointer "/device_groups/0" at "/api/v1/settings/dali" should eventually be 30
    And the JSON pointer "/device_groups/1" at "/api/v1/settings/dali" should eventually be 31
    And the 24-bit query BD FE 3D should eventually be answered with FF by this controller
    And the 24-bit query BF FE 3D should eventually be answered with FF by this controller
    And the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null
    When I PATCH JSON {"enabled":false} to "/api/v1/settings/redundancy"
    Then the response status should be 200
    And the JSON list "/device_groups" at "/api/v1/settings/dali" should eventually be [30]
    And the 24-bit query BF FE 3D should eventually be left unanswered by this controller

  @id:RED-051
  Scenario: A controller without a standby leaves the group whose number was replaced
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/device_groups/0" at "/api/v1/settings/dali" should eventually be 31
    When I export "/api/v1/config/slices/buttons" once it is stored and keep the body
    And I PUT the kept buttons to "/api/v1/config/slices/buttons" with controllers' group 30
    Then the JSON list "/device_groups" at "/api/v1/settings/dali" should eventually be [30]

  @id:RED-052
  Scenario: A standby stays passive while the number of the group moves under a living primary
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    And the mock bus answers 24-bit query "BF FE 3D" with "FF"
    And the mock bus answers 24-bit query "BD FE 3D" with "FF"
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I export "/api/v1/config/slices/buttons" once it is stored and keep the body
    And I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "true"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    When I PUT the kept buttons to "/api/v1/config/slices/buttons" with controllers' group 30
    Then the JSON pointer "/controllers_group" at "/api/v1/redundancy" should eventually be 30
    And the JSON pointer "/controllers_group_confirmed" at "/api/v1/redundancy" should eventually be "true"
    And the arbitration probe "BD FE 3D" should eventually be followed by "BD FE 3D"
    And the JSON pointer "/takeovers" at "/api/v1/redundancy" should eventually be 0
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"

  @id:RED-053
  Scenario: A device nobody knows as a button is named by its answer as what blocks the takeover
    Given a DB4B button with its application controller disabled answers at control-device address 5
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be "segment_answered"
    And the JSON list "/armed_buttons" at "/api/v1/redundancy" should eventually be []
    When the mock bus no longer answers 24-bit query "FF FE 3D"
    Then the JSON pointer "/takeover_blocked_by" at "/api/v1/redundancy" should eventually be null
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
