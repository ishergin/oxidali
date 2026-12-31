@stage-R20
Feature: Master switches — going dark in the evening begins the night

  A master switch that puts its rows out begins the night with its first step,
  in the whole house, in its own rooms or nowhere, and not before the hour the
  night may begin. Turning back on the way takes that night back.

  Background:
    Given lamps 1 to 5 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And room 3 "Study" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 3     |

  @id:MASTER-060
  Scenario Outline: The night begins where the master switch says
    Given it is 23:30 on a Wednesday
    And another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000,"night":"<night>"} is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    And it should be night <place>
    And it should stay night <place> for 1500 ms

    Examples:
      | night       | place         |
      | nowhere     | nowhere       |
      | its_rooms   | in rooms 1, 2 |
      | whole_house | everywhere    |

  @id:MASTER-061
  Scenario: Before the hour the night may begin a master switch only puts out
    Given it is 21:00 on a Wednesday
    And another master has set lamps 1, 2, 3 to level 200
    And master 1 "House" with {"night":"whole_house"} is
      | row    |
      | room 1 |
      | room 2 |
      | room 3 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000, 0200, 0400" and nothing more
    When 600 s pass
    Then it should stay night nowhere for 1500 ms

  @id:MASTER-062
  Scenario: Turning back takes back the night the switch began, and the lamps come on as they were
    Given it is 23:30 on a Wednesday
    And another master has set lamps 1, 2, 3 to level 150
    And master 1 "House" with {"pause_ms":30000,"night":"whole_house"} is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    And it should be night everywhere
    When key 1 is pressed
    Then the lamps should be told "0000, 0096" and nothing more
    And it should be night nowhere

  @id:MASTER-063
  Scenario: A night that was there before the switch stays when the switch turns back
    Given it is 23:30 on a Wednesday
    And the night has begun in the house
    And another master has set lamps 1, 2, 3 to level 150
    And master 1 "House" with {"pause_ms":30000,"night":"whole_house"} is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000, 0096" and nothing more
    And it should stay night everywhere for 1500 ms

  @id:MASTER-064
  Scenario: Good night for the house stops a master switch that is lighting its rooms
    Given it is 23:30 on a Wednesday
    And another master has set lamps 1, 2, 3 to level 0
    And master 1 "House" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
      | room 3 |
    And key 1 leads master 1: toggle
    And key 2 leads the house: good_night
    When key 1 is pressed
    Then the lamps should be told "043C" and nothing more
    When key 2 is pressed
    Then the lamps should end on "0000, 0200, 0400"
    And it should be night everywhere
    Given the DALI mock transport trace is cleared
    When 30 s pass
    And 30 s pass
    Then no lamp should be spoken to for 400 ms

  @id:MASTER-065
  Scenario: A master switch begins the night in those of its rooms where it is evening already
    Given room 2 begins the night by itself with {"hours":{"not_before":"20:30","at_latest":"21:30","until_weekday":"06:00","until_weekend":"08:00"}}
    And it is 21:00 on a Wednesday
    And another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"night":"its_rooms"} is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: off
    When key 1 is pressed
    Then the lamps should be told "0000, 0200" and nothing more
    And it should be night in rooms 2

  @id:MASTER-066
  Scenario: Good night leaves the master switch that is lighting its lamps outside the rooms
    Given it is 23:30 on a Wednesday
    And another master has set lamps 1, 2, 3, 4, 5 to level 0
    And master 1 "House" with {"pause_ms":30000} is
      | row    |
      | lamp 4 |
      | room 1 |
      | lamp 5 |
    And key 1 leads master 1: toggle
    And key 2 leads the house: good_night
    When key 1 is pressed
    Then the lamps should be told "090A" and nothing more
    When key 2 is pressed
    Then the lamps should end on "0000, 0200, 0400, 090A"
    And it should be night everywhere
    Given the DALI mock transport trace is cleared
    When 30 s pass
    Then no lamp should be spoken to for 400 ms
    When 30 s pass
    Then the lamps should be told "070A" and nothing more

  @id:MASTER-067
  Scenario: A good night asked for by a hand on the way outlives a press that turns back
    Given it is 23:30 on a Wednesday
    And another master has set lamps 1, 2, 3, 4 to level 200
    And master 1 "House" with {"pause_ms":30000,"night":"whole_house"} is
      | row    |
      | room 1 |
      | lamp 4 |
    And key 1 leads master 1: toggle
    And key 2 leads the house: good_night
    When key 1 is pressed
    Then it should be night everywhere
    When key 2 is pressed
    And key 1 is pressed
    Then it should stay night everywhere for 1500 ms
