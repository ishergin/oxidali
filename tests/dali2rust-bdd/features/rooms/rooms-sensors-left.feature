@stage-R20
Feature: Rooms — the sensors of a house everybody has left

  A key that puts out every lamp of the house is the last thing a person does
  at home. From then on no sensor lights anything, so that a cat, a curtain or
  the door closing behind the person leaves the house dark. The first press of
  any key says that somebody is back.

  Background:
    Given motion sensors 6 and 7 are on the line
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 12:00 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: toggle
    And key 3 puts out every lamp
    And room 1 listens to motion sensor 6
    And room 2 listens to motion sensor 7

  @id:ROOM-210
  Scenario: Everybody left, and the sensors light nothing until a key is pressed
    Given sensor 6 has seen somebody
    And sensor 6 has seen nobody
    When key 3 is pressed
    Then the JSON pointer "/everybody_left" at "/api/v1/night" should eventually be "true"
    And lamps 1, 2 should be dark
    Given the DALI mock transport trace is cleared
    When 7200 s pass
    And sensor 6 sees somebody
    And sensor 7 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And sensor 7 sees nobody
    And key 1 is pressed
    Then the JSON pointer "/everybody_left" at "/api/v1/night" should eventually be "false"
    And the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 7 sees somebody
    Then the lamps should be told "0250" and nothing more

  @id:ROOM-211
  Scenario: A lamp lit in an empty house by something else still goes out
    When key 3 is pressed
    Then the JSON pointer "/everybody_left" at "/api/v1/night" should eventually be "true"
    When another master sets lamp 1 to level 90
    Then the JSON pointer "/state/power" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "on"
    When sensor 6 sees nobody
    Given the DALI mock transport trace is cleared
    When 1800 s pass
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-212
  Scenario: A key whose page is open for a choice leaves nobody and brings nobody back
    When the screen waits for a key for 60 s
    And key 3 is pressed
    Then the JSON pointer "/everybody_left" at "/api/v1/night" should eventually be "false"
    When sensor 6 sees somebody
    Then the lamps should end on "0064"
