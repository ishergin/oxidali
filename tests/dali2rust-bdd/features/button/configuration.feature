@stage-R19
Feature: Memory bank 2 carries the settings the standard has no command for

  Background:
    Given a DALI bus with buttons at addresses "5"

  @id:BTN-030
  Scenario: Staged settings take effect only when they are committed
    When the controller writes "01" to location 0x10 of memory bank 2 of button 5
    Then button 5 has 4 instances
    When the controller commits memory bank 2 of button 5
    Then button 5 has 3 instances
    And the commit of button 5 reads "00"

  @id:BTN-031
  Scenario: Settings that make no sense are refused whole
    When the controller writes "01" to location 0x10 of memory bank 2 of button 5
    And the controller writes "00" to location 0x12 of memory bank 2 of button 5
    And the controller commits memory bank 2 of button 5
    Then the commit of button 5 reads "02"
    And button 5 has 4 instances

  @id:BTN-032
  Scenario: A locked bank takes no writes
    When the controller writes "01" to location 0x10 of locked memory bank 2 of button 5
    Then the write is not acknowledged

  @id:BTN-033
  Scenario: Committed settings survive a power cycle
    When the controller writes "01" to location 0x10 of memory bank 2 of button 5
    And the controller commits memory bank 2 of button 5
    And the bus loses power for 2 seconds
    Then button 5 has 3 instances
