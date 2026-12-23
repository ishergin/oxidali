@stage-R19
Feature: Firmware reaches a button over the bus and never leaves it without a working image

  Background:
    Given a DALI bus with buttons at addresses "5"
    And firmware "2.0" signed for the button

  @id:BTN-050
  Scenario: A complete signed transfer runs after the restart
    When the controller transfers the firmware to button 5
    Then every block is accepted
    When the controller restarts button 5
    Then button 5 runs firmware "2.0"

  @id:BTN-051
  Scenario: A damaged block is reported and can be sent again
    When the controller transfers the firmware to button 5 with block 2 damaged
    Then block 2 is reported faulty
    When the controller sends block 2 again and finishes
    And the controller restarts button 5
    Then button 5 runs firmware "2.0"

  @id:BTN-052
  Scenario: Firmware with a foreign signature is never started
    Given the firmware is signed by a stranger
    When the controller transfers the firmware to button 5
    And the controller restarts button 5
    Then button 5 runs firmware "1.0"

  @id:BTN-053
  Scenario: An image that never confirms itself is rolled back
    Given the firmware never confirms itself
    When the controller transfers the firmware to button 5
    And the controller restarts button 5
    And 90 seconds pass
    Then button 5 runs firmware "1.0"

  @id:BTN-054
  Scenario: Cancelling a transfer keeps the running firmware and the address
    When the controller cancels the transfer to button 5 after block 2
    Then button 5 runs firmware "1.0"
    And buttons hold the addresses "5"

  @id:BTN-055
  Scenario: A transfer cut short by a power failure leaves the running firmware and can be repeated
    When the bus loses power for 2 seconds after block 2 reached button 5
    Then button 5 runs firmware "1.0"
    When the controller transfers the firmware to button 5
    And the controller restarts button 5
    Then button 5 runs firmware "2.0"

  @id:BTN-056
  Scenario: One broadcast transfer updates every button
    Given a DALI bus with buttons at addresses "5, 6"
    And firmware "2.0" signed for the button
    When the controller transfers the firmware to every button
    Then every block is accepted
    When the controller restarts every button
    Then button 5 runs firmware "2.0"
    And button 6 runs firmware "2.0"

  @id:BTN-057
  Scenario: An image that hears nothing for half an hour is given up
    When the controller transfers the firmware to button 5
    And the controller restarts button 5
    And 1900 seconds pass
    Then button 5 runs firmware "1.0"
