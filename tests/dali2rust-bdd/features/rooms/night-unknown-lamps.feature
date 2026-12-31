@stage-R20
Feature: Night — the lamps whose state nobody knows

  A lamp nobody has set or read since the controller started does not put the
  night off. The settings can have such a lamp asked once before the night: "is
  your lamp on", and "are you there" when it says nothing.

  Background:
    Given lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And it is 22:40 on a Wednesday
    And another master has set lamp 1 to level 100

  @id:NIGHT-017
  Scenario: A lamp whose state nobody knows is asked once an evening before the night when the settings say so
    Given the night is set to {"asks_lamps":true}
    And lamp 2 answers that it is dark
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40","comes_at":"22:43"}
    And lamp 2 should be asked 0 times for 1500 ms
    When 120 s pass
    Then lamp 2 should be asked 1 time for 1500 ms
    When another master sets lamp 1 to level 100
    And another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:42","comes_at":"22:45"}
    When 120 s pass
    Then lamp 2 should be asked 0 times for 1500 ms
    When 60 s pass
    Then it should be night everywhere
    When it gets 07:00
    Then it should be night nowhere
    When it gets 22:40
    And another master sets lamp 1 to level 100
    And another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 120 s pass
    Then lamp 2 should be asked 1 time for 1500 ms

  @id:NIGHT-018
  Scenario: A lamp that turns out to be lit puts the night off
    Given the night is set to {"asks_lamps":true}
    And lamp 2 answers that it is lit
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 120 s pass
    Then the night of the house should say {"dark_since":null}
    When 600 s pass
    Then it should stay night nowhere for 1500 ms
    When another master sets lamp 2 to level 0
    Then the night of the house should say {"dark_since":"22:52"}
    When 180 s pass
    Then it should be night everywhere

  @id:NIGHT-022
  Scenario: A lamp whose state nobody knows is asked nothing when the settings do not say so
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 120 s pass
    Then lamp 2 should hear nothing for 1500 ms
    When 60 s pass
    Then it should be night everywhere
    And lamp 2 should hear nothing for 1500 ms
