@stage-R20
Feature: Redundancy — a master switch of a pair of controllers

  The controller that holds the bus takes a master switch through its list. The
  other one knows the list and not how far it got: it finishes nothing by
  itself, and the next press is for what still burns.

  @id:MASTER-080
  Scenario: The primary dies on the way through a list, and the next press puts out what still burns
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And I add a master "Floor" of
      | row    | on     | pause |
      | lamp 1 | at 100 | 4000  |
      | lamp 2 | at 100 | -     |
    Then the response status should be 200
    When I save {"master":{"master_id":1,"verb":"toggle"}} to key 0 of button 5 for a short_press
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When a person holds key 1 of button 5 for 200 ms
    Then lamp 21 on this bus reaches level 100
    And lamp 20 on this bus reaches level 100
    When a person holds key 1 of button 5 for 200 ms
    Then lamp 20 on this bus reaches level 0
    When this controller loses power
    Then the standby should eventually be active
    When 5000 ms pass on this bus
    Then lamp 21 on this bus reaches level 100
    When a person holds key 1 of button 5 for 200 ms
    Then lamp 21 on this bus reaches level 0
    And lamp 20 on this bus reaches level 0
