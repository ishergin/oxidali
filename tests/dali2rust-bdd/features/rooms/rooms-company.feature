@stage-R20
Feature: Rooms — a light that comes on with others

  A light of a room may come on with another room, lamp, group or channel, and
  goes out when the last of them that asked for it does. The keys and the
  sensors of its own room lead it as before, and a hand is above them all.
  Lamp 1 answers at short address 0, lamp 2 at 1, lamp 3 at 2 and lamp 4 at 3:
  0064 is the hall lit at 100, 043C is the shared lamp 3 lit at 60.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And motion sensors 6 and 7 are on the line
    And lamps 1 to 4 and a panel are on the line
    And another master has set lamps 1, 2, 3, 4 to level 0
    And it is 21:00 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Corridor" is lit by
      | light  | usual | night |
      | lamp 4 | 40    | 1     |
    And key 1 leads room 1: toggle
    And key 3 leads room 2: toggle

  @id:ROOM-220
  Scenario: After sunset the light of the balcony comes on with the hall and goes out with it
    Given the sun is up from six to six at home
    And room 3 "Balcony" is lit by
      | light  | usual | night | with                |
      | lamp 2 | 80    | 2     | -                   |
      | lamp 3 | 60    | 4     | room 1 after sunset |
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0000, 0400" and nothing more

  @id:ROOM-221
  Scenario: The sun goes down over a lit hall, and the light comes on
    Given the sun is up from six to six at home
    And it is 17:00 on a Wednesday
    And room 3 "Balcony" is lit by
      | light  | usual | night | with                |
      | lamp 3 | 60    | 4     | room 1 after sunset |
    When key 1 is pressed
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When it gets 18:10
    Then the lamps should be told "043C" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0000, 0400" and nothing more

  @id:ROOM-222
  Scenario: At night the mirror comes on with the corridor and burns ten minutes after it
    Given room 3 "Bathroom" is lit by
      | light  | usual | night | with            |
      | lamp 3 | 60    | 4     | room 2 at night |
    When key 3 is pressed
    Then the lamps should be told "0628" and nothing more
    When key 3 is pressed
    Then the lamps should be told "0628, 0600" and nothing more
    Given the DALI mock transport trace is cleared
    And the night has begun in the house
    When key 3 is pressed
    Then the lamps should be told "0601, 0404" and nothing more
    Given the DALI mock transport trace is cleared
    When key 3 is pressed
    Then the lamps should be told "0600" and nothing more
    Given the DALI mock transport trace is cleared
    When 590 s pass
    Then no lamp should be spoken to for 1500 ms
    When 20 s pass
    Then the lamps should be told "0400" and nothing more

  @id:ROOM-223
  Scenario: A light two rooms asked for goes out with the last of them
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with           |
      | lamp 3 | 60    | 4     | room 1, room 2 |
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    Given the DALI mock transport trace is cleared
    When key 3 is pressed
    Then the lamps should be told "0628" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0628, 0000" and nothing more
    When key 3 is pressed
    Then the lamps should be told "0628, 0000, 0600, 0400" and nothing more

  @id:ROOM-224
  Scenario: The key of its own room lights the room around it, and then puts all of it out
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 2     | -      |
      | lamp 3 | 60    | 4     | room 1 |
    And key 2 leads room 3: toggle
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    Given the DALI mock transport trace is cleared
    When key 2 is pressed
    Then the lamps should be told "043C, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When key 2 is pressed
    Then the lamps should be told "0400, 0200" and nothing more

  @id:ROOM-225
  Scenario: When the neighbour lit all there is in the room, its key puts it out
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And key 2 leads room 3: toggle
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    Given the DALI mock transport trace is cleared
    When key 2 is pressed
    Then the lamps should be told "0400" and nothing more

  @id:ROOM-226
  Scenario: A light its own key lit stays when the neighbour goes out
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 2     | -      |
      | lamp 3 | 60    | 4     | room 1 |
    And key 2 leads room 3: toggle
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    When key 2 is pressed
    Then the lamps should end on "0064, 0250, 043C"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-227
  Scenario: The sensor puts the hall out, and the light burns ten minutes more
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And room 1 listens to motion sensor 6
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 043C" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0000" and nothing more
    Given the DALI mock transport trace is cleared
    When 590 s pass
    Then no lamp should be spoken to for 1500 ms
    When 20 s pass
    Then the lamps should be told "0400" and nothing more

  @id:ROOM-228
  Scenario: Somebody comes back in the ten minutes, and the light stays
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And room 1 listens to motion sensor 6
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 043C" and nothing more
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0064, 043C, 0000" and nothing more
    Given the DALI mock transport trace is cleared
    Then no lamp should be spoken to for 1500 ms
    When 300 s pass
    And sensor 6 sees somebody
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When 900 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-229
  Scenario: A key that only puts out ends the ten minutes at once
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And room 1 listens to motion sensor 6
    And key 4 leads room 1: off
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 043C" and nothing more
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0064, 043C, 0000" and nothing more
    When key 4 is pressed
    Then the lamps should end on "0000, 0400"

  @id:ROOM-230
  Scenario: Good night puts the shared light out at once
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And key 4 leads the house: good_night
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    When key 4 is pressed
    Then the lamps should end on "0000, 0400, 0600"
    Given the DALI mock transport trace is cleared
    When 900 s pass
    Then no lamp should be spoken to for 1500 ms
    When key 1 is pressed
    Then the lamps should be told "0003, 0404" and nothing more

  @id:ROOM-231
  Scenario: The night of its own room puts the light out though the hall still burns
    Given room 3 "Bedroom" is lit by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 2     | -      |
      | lamp 3 | 60    | 4     | room 1 |
    And room 3 begins the night by itself with {}
    And key 4 leads room 3: good_night
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    Given the DALI mock transport trace is cleared
    When key 4 is pressed
    Then the lamps should end on "0200, 0400"
    Given the DALI mock transport trace is cleared
    When 900 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-232
  Scenario: The keys of its room do not touch a light the room does not lead
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   | own |
      | lamp 2 | 80    | 2     | -      | yes |
      | lamp 3 | 60    | 4     | room 1 | no  |
    And key 2 leads room 3: toggle
    When key 2 is pressed
    Then the lamps should be told "0250" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0250, 0064, 043C" and nothing more
    When key 2 is pressed
    Then the lamps should be told "0250, 0064, 043C, 0200" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0000, 0400" and nothing more

  @id:ROOM-233
  Scenario: A light put out by hand stays dark until the hall is lit anew
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    When another master sets lamp 3 to level 0
    And 3600 s pass
    Then no lamp should be spoken to for 1500 ms
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000, 0064, 043C" and nothing more

  @id:ROOM-234
  Scenario: A sensor of the neighbour does not light in ten minutes what a hand put out
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And room 1 listens to motion sensor 6
    And key 2 leads room 3: toggle
    When key 2 is pressed
    Then the lamps should be told "043C" and nothing more
    When key 2 is pressed
    Then the lamps should be told "043C, 0400" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 6 sees somebody
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When 900 s pass
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0000" and nothing more
    When sensor 6 sees somebody
    Then the lamps should be told "0000, 0064, 043C" and nothing more

  @id:ROOM-235
  Scenario: The light comes on with the first step of the hall and goes out after the last
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    When room 1 is now lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 2000  |
      | lamp 2 | 80    | 2     | -     |
    And key 1 is pressed
    Then the lamps should be told "0064, 043C, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0200, 0000, 0400" and nothing more

  @id:ROOM-236
  Scenario: A lamp or a group leads a light as a room does, whoever lit it
    Given lamps 1 to 2 are in group 5
    And room 3 "Balcony" is lit by
      | light  | usual | night | with    |
      | lamp 3 | 60    | 4     | group 5 |
    When room 2 is now lit by
      | light  | usual | night | with   |
      | lamp 4 | 40    | 1     | lamp 2 |
    And another master sets lamp 1 to level 90
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/3" should eventually be "60"
    And the JSON pointer "/state/power" at "/api/v1/adapters/0/virtual-lamps/4" should stay "off" for 500 ms
    When another master sets lamp 2 to level 90
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/4" should eventually be "40"
    When another master sets lamp 2 to level 0
    Then lamps 4 should be dark
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/3" should stay "60" for 1500 ms
    When another master sets lamp 1 to level 0
    Then lamps 3 should be dark

  @id:ROOM-237
  Scenario: A light whose cell is dark stays dark
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | -     | room 1 |
    And the night has begun in the house
    When key 1 is pressed
    Then the lamps should be told "0003" and nothing more

  @id:ROOM-238
  Scenario: The sensor of its own room lights the room around the light and puts out only its own
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 2     | -      |
      | lamp 3 | 60    | 4     | room 1 |
    And room 3 listens to motion sensor 7
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    When sensor 7 sees somebody
    Then the lamps should end on "0064, 0250, 043C"
    Given the DALI mock transport trace is cleared
    When sensor 7 sees nobody
    And 1800 s pass
    Then the lamps should be told "0200" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0000, 0400" and nothing more

  @id:ROOM-239
  Scenario: Everybody left, and no shared light comes back
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with           |
      | lamp 3 | 60    | 4     | room 1, room 2 |
    And key 4 puts out every lamp
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    When key 4 is pressed
    Then lamps 1, 3 should be dark
    Given the DALI mock transport trace is cleared
    When 900 s pass
    Then no lamp should be spoken to for 1500 ms
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more

  @id:ROOM-240
  Scenario: After a restart the light goes out with a room whose state nobody has read
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And key 4 leads room 1: off
    When I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I restart the host stack
    And another master sets lamp 3 to level 60
    Then no lamp should be spoken to for 1500 ms
    When key 4 is pressed
    Then the lamps should be told "0000, 0400" and nothing more

  @id:ROOM-248
  Scenario: The sensor of its room does not put out a light the neighbour asked for
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 2     | -      |
      | lamp 3 | 60    | -     | room 1 |
    And room 3 listens to motion sensor 7
    When key 1 is pressed
    Then the lamps should be told "0064, 043C" and nothing more
    Given the night has begun in the house
    And the DALI mock transport trace is cleared
    When sensor 7 sees somebody
    Then the lamps should be told "0202" and nothing more

  @id:ROOM-249
  Scenario: Good night in the hall ends the ten minutes at once
    Given room 3 "Balcony" is lit by
      | light  | usual | night | with   |
      | lamp 3 | 60    | 4     | room 1 |
    And room 1 listens to motion sensor 6
    And room 1 begins the night by itself with {}
    And key 4 leads room 1: good_night
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 043C" and nothing more
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0064, 043C, 0000" and nothing more
    When key 4 is pressed
    Then the lamps should end on "0000, 0400"
