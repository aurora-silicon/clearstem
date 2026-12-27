CC      := gcc
CFLAGS  := -O2 -Wall -Wextra -Werror -std=c11
FT_HB   := $(shell pkg-config --cflags --libs freetype2 harfbuzz)
LDFLAGS := $(FT_HB) -lm

.PHONY: all clean test snapshots

all: libpgoc_compare.so pgoc_investigate

libpgoc_compare.so: src/pgoc_geom.c src/clearstem_baselines.c src/pgoc_compare_lib.c src/pgoc_geom.h src/clearstem_baselines.h
	$(CC) $(CFLAGS) -fPIC -shared src/pgoc_geom.c src/clearstem_baselines.c src/pgoc_compare_lib.c -o $@ $(LDFLAGS)

pgoc_investigate: src/pgoc_geom.c src/clearstem_baselines.c src/pgoc_investigate.c src/pgoc_geom.h src/clearstem_baselines.h
	$(CC) $(CFLAGS) src/pgoc_geom.c src/clearstem_baselines.c src/pgoc_investigate.c -o $@ $(LDFLAGS)

snapshots: libpgoc_compare.so
	python3 viewer.py --snapshot results/snapshots

clean:
	rm -f libpgoc_compare.so pgoc_investigate
