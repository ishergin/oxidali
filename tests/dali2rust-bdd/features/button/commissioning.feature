@stage-R19
Feature: A controller finds, addresses and identifies bus-powered buttons

  @id:BTN-010
  Scenario: Random addressing separates two new buttons
    Given a DALI bus with 2 buttons without addresses
    When the controller commissions control devices from address 10
    Then buttons hold the addresses "10, 11"

  @id:BTN-011
  Scenario: Instances that answer differently produce a violating backward frame
    Given a DALI bus with buttons at addresses "5"
    And key 2 of button 5 uses event scheme 2
    When the controller sends "0B FF 8B"
    Then the answer is a violation

  @id:BTN-012
  Scenario: Memory bank 0 identifies the button and names bank 2 as the last one
    Given a DALI bus with buttons at addresses "5"
    When the controller reads 27 bytes of memory bank 0 of button 5 from location 0
    Then byte 0x02 of the reading is 0x02
    And byte 0x17 of the reading is 0x08
    And byte 0x18 of the reading is 0x01

  @id:BTN-067
  Scenario: The serial number names the product and tells two buttons apart
    Given a DALI bus with buttons at addresses "5, 6"
    When the controller reads 8 bytes of memory bank 0 of button 5 from location 11
    Then byte 0x0B of the reading is 0xDB
    And byte 0x0C of the reading is 0x4B
    And button 6 answers the same reading of memory bank 0 with other bytes

  @id:BTN-013
  Scenario: An address survives a power cycle once the controller has saved it
    Given a DALI bus with 1 buttons without addresses
    When the controller commissions control devices from address 10
    And the controller sends "15 FE 21" twice
    And the bus loses power for 2 seconds
    Then buttons hold the addresses "10"

  @id:BTN-014
  Scenario: A power failure of 600 ms counts as a power cycle, one of 400 ms does not
    Given a DALI bus with buttons at addresses "5"
    When the controller sends "0B FE 01" twice
    And the bus loses power for 400 ms
    And the controller sends "0B FE 30"
    Then the answer is "48"
    When the bus loses power for 600 ms
    And the controller sends "0B FE 30"
    Then the answer is "68"

  @id:BTN-015
  Scenario: A button told to do so announces itself after a power cycle
    Given a DALI bus with buttons at addresses "5"
    When the controller sends "0B FE 1F" twice
    And the bus loses power for 2 seconds
    And 6 seconds pass
    Then the buttons send exactly "FE E0 45"
