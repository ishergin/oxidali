@stage-R20
Feature: Rooms — the rows that go by HCL, and what the schedules say of a room

  A row that goes by HCL keeps a number of its own for the time the schedule is
  silent. A room tells for each light which schedules lead its brightness and
  what they say now, and names the schedules whose brightness its lamps do not
  take: such a schedule neither lights them nor puts them out. Lamp 1 answers at
  short address 0, lamp 2 at 1 and lamp 3 at 2: 0096 is lamp 1 lit at 150.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 18:05 on a Wednesday
    And lamps 1 to 2 are in group 1
    And room 1 "Hall" is lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | yes |
      | lamp 2 | 80    | 3     | -   |
      | lamp 3 | 60    | 3     | -   |

  @id:ROOM-285
  Scenario: The room tells what the schedules say of each light, whether its row goes by them or not
    When schedule "evening" leads group 1 by
      | at    | level | kelvin |
      | 18:00 | 150   | 3000   |
    And schedule "colour" leads every lamp by
      | at    | level | kelvin |
      | 18:00 | -     | 3000   |
    Then room 1 should be lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | yes |
      | lamp 2 | 80    | 3     | -   |
      | lamp 3 | 60    | 3     | -   |
    And the lights of room 1 should hear from the schedules
      | light  | hears       |
      | lamp 1 | evening 150 |
      | lamp 2 | evening 150 |
      | lamp 3 | nobody      |
    And room 1 should say {"only_colour_from":["evening"]}
    When schedule "evening" goes on by
      | at    | level | kelvin |
      | 19:00 | 150   | 3000   |
    Then the lights of room 1 should hear from the schedules
      | light  | hears        |
      | lamp 1 | evening null |
      | lamp 2 | evening null |
      | lamp 3 | nobody       |

  @id:ROOM-286
  Scenario: Without a schedule the row is kept, hears nobody and lights at its own number
    Given key 1 leads room 1: toggle
    Then the lights of room 1 should hear from the schedules
      | light  | hears  |
      | lamp 1 | nobody |
      | lamp 2 | nobody |
      | lamp 3 | nobody |
    And room 1 should say {"only_colour_from":[]}
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should end on "0064, 0250, 043C"

  @id:ROOM-287
  Scenario Outline: A row that has nobody to ask is refused by its field
    When I light room 1 by
      | light     | usual   | night | hcl |
      | lamp 2    | 80      | 3     | -   |
      | <light>   | <usual> | 3     | yes |
    Then the response status should be 422
    And the JSON error should be "invalid_value"
    And the answer should say {"field":"rows[1].usual_by_hcl"}

    Examples:
      | light     | usual |
      | channel 5 | 100   |
      | lamp 1    | -     |

  @id:ROOM-288
  Scenario: The backup of the rooms brings back the rows that go by HCL and their numbers
    When I export "/api/v1/config/slices/rooms" and keep the body
    And room 1 is now lit by
      | light  | usual | night | hcl |
      | lamp 1 | 50    | 3     | -   |
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the response status should be 202
    And the last operation eventually succeeds
    And room 1 should be lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | yes |
      | lamp 2 | 80    | 3     | -   |
      | lamp 3 | 60    | 3     | -   |

  @id:ROOM-289
  Scenario: A restart keeps the rows that go by HCL
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And key 1 leads room 1: toggle
    When I restart the host stack
    Then the rooms should eventually be "1 Hall"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should end on "0096, 0250, 043C"
