@stage-R19
Feature: A bus-powered button reports its keys as Part 103 events

  Background:
    Given a DALI bus with buttons at addresses "5, 6"
    And a controller queries every button each 10 seconds

  @id:BTN-001
  Scenario: A short press is one event, and the button drives no lamp while a controller is present
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-002
  Scenario Outline: The event names its source by the configured scheme
    Given button 5 belongs to device group 2 and its key 2 to instance group 9
    And key 2 of button 5 uses event scheme <scheme>
    When key 2 of button 5 is held for 200 ms
    Then the buttons send exactly "<frame>"

    Examples:
      | scheme | frame    |
      | 0      | 82 84 02 |
      | 1      | 0A 04 02 |
      | 2      | 0A 84 02 |
      | 3      | 84 04 02 |
      | 4      | D2 04 02 |

  @id:BTN-003
  Scenario: A long press starts, repeats and stops
    When key 1 of button 5 is held for 860 ms
    Then the buttons send exactly "82 80 09, 82 80 0B, 82 80 0B, 82 80 0C"

  @id:BTN-004
  Scenario: Two buttons pressed at the same instant both deliver their events
    Given key 1 of button 5 uses event scheme 2
    And key 1 of button 6 uses event scheme 2
    When key 1 of buttons 5 and 6 is held for 200 ms
    Then the buttons send in any order "0A 80 02, 0C 80 02"

  @id:BTN-005
  Scenario: Quiescent mode silences the button until it is stopped
    When the controller sends "0B FE 1D" twice
    And key 1 of button 5 is held for 200 ms
    Then the buttons send nothing
    When the controller sends "0B FE 1E" twice
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-006
  Scenario: A turn of the encoder is reported as a position, and the last position is always sent
    Given button 5 is configured with port mode 1
    When the encoder of button 5 turns 3 detents clockwise within 40 ms
    Then the last frame from the buttons is "84 82 03"
    And at most 2 frames came from the buttons

  @id:BTN-007
  Scenario: A key held for twenty seconds is reported stuck, and free once it is released
    When key 1 of button 5 is held for 21000 ms
    Then the buttons send at the end "82 80 0F, 82 80 0E"

  @id:BTN-008
  Scenario: A double press is recognised once the controller sets its time
    Given key 1 of button 5 reports double presses within 300 ms
    When key 1 of button 5 is pressed twice 100 ms apart
    Then the buttons send exactly "82 80 05"
    When key 1 of button 5 is held for 100 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-009
  Scenario: A key pressed while the bus is without power is never reported
    When key 1 of button 5 is held for 100 ms while the bus is without power
    Then the buttons send nothing
    When key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"
