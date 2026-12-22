@stage-R19
Feature: A button drives lamps by itself when its controller is lost

  Background:
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3 with a level check
    And key 2 of button 5 dims group 3 in alternating directions

  @id:BTN-020
  Scenario: Losing the controller hands the lamps to the button after the timeout, without touching them
    Given a controller queries every button each 10 seconds
    When 60 seconds pass
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"
    When the controller falls silent for 31 seconds
    Then the buttons send nothing
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "87 93, 87 05, 82 80 02"

  @id:BTN-021
  Scenario: The controller takes the lamps back after two queries
    Given the controller falls silent for 31 seconds
    When the controller queries button 5 once
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "87 93, 87 05, 82 80 02"
    When the controller queries button 5 once
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-022
  Scenario: Several lit lamps answering over each other mean the group is on
    Given the controller falls silent for 31 seconds
    And lamps 20 and 21 are on
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "87 93, 87 00, 82 80 02"
    And lamps 20 and 21 are off

  @id:BTN-023
  Scenario: Each long press dims the other way
    Given the controller falls silent for 31 seconds
    And lamps 20 and 21 are on
    When key 2 of button 5 is held for 700 ms
    Then the buttons send the lamp command "87 01"
    When key 2 of button 5 is held for 700 ms
    Then the buttons send the lamp command "87 02"

  @id:BTN-024
  Scenario: A disabled application controller never drives a lamp
    When the controller sends "0B FE 17" twice
    And the controller falls silent for 31 seconds
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-025
  Scenario Outline: Two buttons toggling the same lamps each act on what the other left, or act as one
    Given a DALI bus with buttons at addresses "5, 6"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3 with a level check
    And key 1 of button 6 toggles group 3 with a level check
    And the controller falls silent for 31 seconds
    When key 1 of buttons 5 and 6 is held for 200 ms, the second <delay> ms later
    Then the lamp commands from the buttons are "<commands>"
    And lamps 20 and 21 are <state>

    Examples:
      | delay | commands                   | state |
      | 0     | 87 93, 87 05, 87 05        | on    |
      | 8     | 87 93, 87 05, 87 93, 87 00 | off   |
      | 60    | 87 93, 87 05, 87 93, 87 00 | off   |

  @id:BTN-026
  Scenario: A turn of the encoder switches dark lamps on and dims them when the controller is lost
    Given button 5 is configured with port mode 1
    And the encoder of button 5 dims group 3
    And the controller falls silent for 31 seconds
    When the encoder of button 5 turns 3 detents clockwise within 900 ms
    Then the lamp commands from the buttons are "87 08, 87 01, 87 01"

  @id:BTN-027
  Scenario: Quiescent mode silences lamp commands as well
    Given the controller falls silent for 31 seconds
    When the controller sends "FF FE 1D" twice
    And key 1 of button 5 is held for 200 ms
    Then the buttons send nothing

  @id:BTN-028
  Scenario: Nothing can come between a level query and the command that follows it
    Given the controller falls silent for 31 seconds
    When key 1 of button 5 is held for 200 ms
    Then the button sends "87 05" as a transaction with "87 93"
