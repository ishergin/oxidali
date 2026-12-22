@stage-R19
Feature: A phone sets up a button and updates it through its NFC tag

  Background:
    Given a DALI bus with buttons at addresses "5"
    And button 5 carries a protected NFC tag

  @id:BTN-060
  Scenario: Settings left on the tag by a phone take effect
    When a phone writes to the tag of button 5 that key 1 toggles group 3
    Then the phone reads "accepted" for the settings of button 5
    When the controller falls silent for 31 seconds
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "87 05, 82 80 02"

  @id:BTN-061
  Scenario: A tag that anybody may write changes nothing
    Given button 5 carries an unprotected NFC tag
    When a phone writes to the tag of button 5 that key 1 toggles group 3
    Then the phone reads "unprotected" for the settings of button 5
    When the controller falls silent for 31 seconds
    And key 1 of button 5 is held for 200 ms
    Then the buttons send exactly "82 80 02"

  @id:BTN-062
  Scenario: Settings without a meaning are refused as a whole
    When a phone writes settings with the unknown port mode 9 to the tag of button 5
    Then the phone reads "refused" for the settings of button 5
    And button 5 has 4 instances

  @id:BTN-063
  Scenario: The tag does not undo what the controller changed later
    When a phone writes to the tag of button 5 that key 1 toggles group 3
    And the controller writes "01" to location 0x10 of memory bank 2 of button 5
    And the controller commits memory bank 2 of button 5
    And the bus loses power for 5 seconds
    And 10 seconds pass
    Then button 5 has 3 instances

  @id:BTN-064
  Scenario: A phone installs signed firmware
    Given firmware "2.0" signed for the button
    When a phone sends the firmware to button 5 and installs it
    Then the phone is told "complete"
    And button 5 runs firmware "2.0"

  @id:BTN-065
  Scenario: A phone cannot install firmware signed by a stranger
    Given firmware "2.0" signed for the button
    And the firmware is signed by a stranger
    When a phone sends the firmware to button 5 and installs it
    Then the phone is told "refused"
    And button 5 runs firmware "1.0"

  @id:BTN-066
  Scenario: The button keeps answering the bus while a phone sends firmware
    Given firmware "2.0" signed for the button
    When a phone sends the firmware to button 5 while the controller queries it
    Then every query is answered
