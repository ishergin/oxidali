@stage-R19
Feature: A button drives lamps by itself when no controller answers its question

  Background:
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 9
    And key 1 of button 5 toggles group 3
    And key 2 of button 5 dims group 3 in alternating directions

  @id:BTN-020
  Scenario: A controller that answers keeps the lamps
    Given 1 controller belongs to device group 9
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02, 93 FE 3D"
    And lamps 20 and 21 are off

  @id:BTN-021
  Scenario: The press that nobody answers switches the lamps itself
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02, 93 FE 3D, 93 FE 3D, 87 93, 87 91, 87 05"
    And lamps 20 and 21 are on

  @id:BTN-022
  Scenario: Several lit lamps answering over each other mean the group is on
    Given lamps 20 and 21 are on
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02, 93 FE 3D, 93 FE 3D, 87 93, 87 00"
    And lamps 20 and 21 are off

  @id:BTN-023
  Scenario: Each long press dims the other way
    Given lamps 20 and 21 are on
    When key 2 of button 5 is held for 700 ms
    Then the buttons send the lamp command "87 01"
    When key 2 of button 5 is held for 700 ms
    Then the buttons send the lamp command "87 02"

  @id:BTN-024
  Scenario: A disabled application controller asks nobody and never drives a lamp
    When the controller sends "0B FE 17" twice
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-025
  Scenario Outline: Two buttons toggling the same lamps each act on what the other left, or act as one
    Given a DALI bus with buttons at addresses "5, 6"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And key 1 of button 6 toggles group 3
    When key 1 of buttons 5 and 6 is held for 200 ms, the second <delay> ms later
    Then the lamp commands from the buttons are "<commands>"
    And lamps 20 and 21 are <state>

    Examples:
      | delay | commands                          | state |
      | 0     | 87 93, 87 91, 87 05, 87 93, 87 00 | off   |
      | 60    | 87 93, 87 91, 87 05, 87 93, 87 00 | off   |

  @id:BTN-026
  Scenario: A turn of the encoder switches dark lamps on and dims them
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 is configured with port mode 1
    And the encoder of button 5 dims group 3
    When the encoder of button 5 turns 3 detents clockwise within 900 ms
    Then the lamp commands from the buttons are "87 93, 87 91, 87 08, 87 03, 87 03"

  @id:BTN-027
  Scenario: Quiescent mode silences lamp commands and questions as well
    When the controller sends "FF FE 1D" twice
    And key 1 of button 5 is held for 200 ms
    Then the buttons send nothing

  @id:BTN-028
  Scenario: Nothing can come between a level query and the command that follows it
    Given lamps 20 and 21 are on
    When key 1 of button 5 is held for 200 ms
    Then the button sends "87 00" as a transaction with "87 93"

  @id:BTN-070
  Scenario: Two controllers answering over each other keep the lamps
    Given 2 controllers belong to device group 9
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02, 93 FE 3D"

  @id:BTN-071
  Scenario: Every press asks anew, so the lamps change hands without any timeout
    When key 1 of button 5 is held for 200 ms
    Then lamps 20 and 21 are on
    When 1 controller belongs to device group 9
    And the buttons have sent what they had to send
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02, 93 FE 3D"
    And lamps 20 and 21 are on

  @id:BTN-072
  Scenario: A list of commands runs to its end and lets events through its pause
    Given key 3 of button 5 switches group 3 on and 3000 ms later off
    When key 3 of button 5 is held for 200 ms
    Then lamps 20 and 21 are on
    When key 4 of button 5 is held for 200 ms
    Then the buttons send exactly "82 88 02, 93 FE 3D, 93 FE 3D, 87 05, 82 8C 02"
    When 3 seconds pass
    Then lamps 20 and 21 are off

  @id:BTN-073
  Scenario: A colour temperature and a level reach the lamps as one change
    Given key 3 of button 5 sets group 3 to 370 mirek at level 200
    When key 3 of button 5 is held for 200 ms
    Then the lamp commands from the buttons are "A3 72, C3 01, C1 08, 87 E7, 86 C8"
    And the button sends "86 C8" as a transaction with "87 E7"

  @id:BTN-074
  Scenario: An action on two presses changes no event the button sends
    Given two presses of key 3 of button 5 switch group 3 to the maximum
    When key 3 of button 5 is pressed twice 100 ms apart
    Then the buttons send exactly "82 88 02, 82 88 02, 93 FE 3D, 93 FE 3D, 87 05"
