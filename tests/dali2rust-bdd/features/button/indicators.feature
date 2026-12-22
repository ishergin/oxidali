@stage-R19
Feature: Part 332 feedback lights the key indicators within the power budget

  Background:
    Given a DALI bus with buttons at addresses "5"
    And button 5 has indicators fitted

  @id:BTN-040
  Scenario: Selecting an instance group lights its key and darkens the others
    Given key 1 of button 5 has primary instance group 1
    And key 2 of button 5 has primary instance group 2
    When the controller sends "0B FD 21"
    Then the lit indicators of button 5 are "1"
    When the controller sends "0B FD 22"
    Then the lit indicators of button 5 are "2"

  @id:BTN-041
  Scenario: Low stored energy keeps every indicator dark
    Given the stored supply of button 5 is 5000 mV
    When the controller sends "0B FD 10"
    Then the lit indicators of button 5 are ""

  @id:BTN-042
  Scenario: A button without indicators has no feedback feature
    Given a DALI bus with buttons at addresses "5"
    When the controller sends "0B FD 4F"
    Then there is no answer

  @id:BTN-043
  Scenario: Identification starts on the repeated command only and ends by itself
    When the controller sends "0B FE 00"
    Then no indicator of button 5 blinks
    When the controller sends "0B FE 00" twice
    Then every indicator of button 5 blinks
    When 10 seconds pass
    Then no indicator of button 5 blinks
