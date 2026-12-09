CLANGUNWARN:=$(shell if cc 2>&1 | grep clang >/dev/null; then echo "-Qunused-arguments"; fi)
CFLAGS:=-rdynamic -std=c99 -Wall -Wno-unused-function -Iinclude/ -Ilibmp/ -Iatomic_ops/src/ $(CLANGUNWARN) $(CFLAGS)
LDFLAGS:=-lm -lpthread -ldl -lgc $(LDFLAGS)
# homebrew on apple silicon (for gc.h / libgc)
CFLAGS+=$(if $(wildcard /opt/homebrew),-I/opt/homebrew/include)
LDFLAGS+=$(if $(wildcard /opt/homebrew),-L/opt/homebrew/lib)

# optimized by default; BUILD=debug for -O0 (easier stepping in a debugger), BUILD=release for -O3
ifeq ($(BUILD),debug)
	CFLAGS+=-ggdb -O0
else ifeq ($(BUILD),release)
	CFLAGS+=-ggdb -O3
else
	CFLAGS+=-ggdb -O2
endif
ifeq ($(GCOV),1)
	CFLAGS+=-fprofile-arcs -ftest-coverage
	LDFLAGS+=-fprofile-arcs -ftest-coverage
endif

ifeq ($(VALGRIND),1)
	TOOL=valgrind --leak-check=full --track-origins=yes --suppressions=libgc.supp
	TOOL=valgrind -q --track-origins=yes --suppressions=libgc.supp
endif
ifeq ($(GDB),1)
ifneq ($(shell which gdb),)
	TOOL=gdb --args
else
	TOOL=lldb --
endif
endif
ifeq ($(DDD),1)
	TOOL=ddd --args
endif

LIBMP:=libmp/libtommath.a

TLG_MODULES=modules/sizzle.tl
MODULES:=$(shell echo modules/*.tl) $(TLG_MODULES)
BIN_MODULES:=$(MODULES:.tl=.tlb)
#C_MODULES=cmodules/zlib.mod cmodules/openssl.mod cmodules/audio.mod cmodules/sdl.mod

all: tl $(C_MODULES) $(TLG_MODULES) $(BIN_MODULES) modules/tldoc.txt

# doc index for the repl (/doc and completion), built from the //. and #. doc comments
modules/tldoc.txt: docindex.tl vm/*.c modules/*.tl tl
	TL_MODULE_PATH=./modules ./tl docindex.tl $@ vm/*.c modules/*.tl

# these targets require a working language
BOOTFILES:=boot/init.tlb.h boot/compiler.tlb.h boot/hotelparser.o boot/jsonparser.o boot/xmlparser.o

# they always come from boot/pregen (committed), never from an installed tl: that may be older
# than this checkout and unable to compile it
PREGEN:=init.tlb.h compiler.tlb.h tlmeta.c hotelparser.c jsonparser.c xmlparser.c
$(addprefix boot/,$(PREGEN)): boot/%: boot/pregen/%
	cp $< $@

boot/hotelparser.o: Makefile include/*.h config.h boot/hotelparser.c boot/tlmeta.c
	$(CC) $(subst -Wall,,$(CFLAGS)) -c boot/hotelparser.c -o boot/hotelparser.o
boot/jsonparser.o: Makefile include/*.h config.h boot/jsonparser.c boot/tlmeta.c
	$(CC) $(subst -Wall,,$(CFLAGS)) -c boot/jsonparser.c -o boot/jsonparser.o
boot/xmlparser.o: Makefile include/*.h config.h boot/xmlparser.c boot/tlmeta.c
	$(CC) $(subst -Wall,,$(CFLAGS)) -c boot/xmlparser.c -o boot/xmlparser.o

# regenerate boot/pregen with this checkout's own tl and tlmeta (and its tlmeta-base.tl, hence the
# checkout on the module path), then rebuild tl from it; needed
# after a change to modules/init.tl, modules/compiler.tl, hotelparser/*.tlg or hotelparser/tlmeta.c
pregen: tl tlmeta
	TL_MODULE_PATH=./modules:./cmodules ./tl ./tlcompiler modules/init.tl -c
	TL_MODULE_PATH=./modules:./cmodules ./tl ./tlcompiler modules/compiler.tl -c
	cp modules/init.tlb.h modules/compiler.tlb.h boot/pregen/
	rm -f hotelparser/tlmeta.tl
	TL_MODULE_PATH=$(CURDIR)/modules:$(CURDIR)/cmodules:$(CURDIR) \
		$(MAKE) -C hotelparser boot TL="$(CURDIR)/tl" TLMETA="$(CURDIR)/tl $(CURDIR)/tlmeta"
	cp boot/tlmeta.c boot/hotelparser.c boot/jsonparser.c boot/xmlparser.c boot/pregen/
	$(MAKE) tl
.PHONY: pregen

# handy start target
run: tl
	TL_MODULE_PATH=./modules:./cmodules $(TOOL) ./tl run.tl
	#./tlcompiler run.tl
	#TL_MODULE_PATH=./modules:./cmodules $(TOOL) ./tl --init run.tlb
	#TL_MODULE_PATH=./modules:./cmodules $(TOOL) ./tl

# test targets
unit-test: tl $(BOOTFILES)
	$(MAKE) -C vm test
test-noboot: tl
	cd test/noboot/ && ./run.sh
test: unit-test test-noboot $(TLG_MODULES) $(C_MODULES)
	TL_MODULE_PATH=./modules:./cmodules $(TOOL) ./tl runspec.tl
	cd test/ && TL_MODULE_PATH=../modules:../cmodules $(TOOL) ../tl tester.tl

$(LIBMP):
	cd libmp && make

ev.o: libev/*.c libev/*.h config.h Makefile
	$(CC) $(subst -Werror,,$(subst -Wall,,$(CFLAGS))) -Wno-extern-initializer -Wno-bitwise-op-parentheses -Wno-unused -Wno-comment -c libev/ev.c -o ev.o

tl: $(BOOTFILES) ev.o $(LIBMP) llib/*.h llib/*.c vm/*.c vm/*.h include/*.h Makefile
	$(MAKE) -C vm tl
	rm -f tl # a new file, not overwritten in place: macOS kills binaries changed in place
	cp vm/tl tl

$(C_MODULES): cmodules/*.c
	$(MAKE) -C cmodules

# meta parser and modules depending on it
tlmeta: tlmeta.tlg tl tlmeta-base.tl boot-tlmeta.tl
	TL_MODULE_PATH=./modules ./tl boot-tlmeta.tl tlmeta.tlg tlmeta
	chmod 755 tlmeta

modules/sizzle.tl: modules/sizzle.tlg tl tlmeta
	TL_MODULE_PATH=./modules ./tl tlmeta modules/sizzle.tlg modules/sizzle.tl

modules/sizzle.tlb: modules/sizzle.tl
modules/%.tlb: modules/%.tl tl
	TL_MODULE_PATH=modules:cmodules ./tl ./tlcompiler $^ $@

clean:
	rm -rf tl *.o *.a *.so *.dylib tl.dSYM test/noboot/*.log
	rm -f modules/sizzle.tl
	rm -f modules/*.tlb
	rm -f modules/tldoc.txt
	rm -f tlmeta
	rm -rf gcov*html vm/gcov*html *.gcda *.gcno vm/*.gcda vm/*.gcno boot/*.gcda boot/*.gcno
	rm -f docgen.tl doc.html
	$(MAKE) -C vm clean
	$(MAKE) -C cmodules clean
ifndef NO_GRAPHICS
	$(MAKE) -C graphics clean
endif
	rm -rf boot/*.tlb boot/*.tl boot/*.o
distclean: clean
	rm -f $(LIBMP) libmp/*.o
dist-clean: distclean

docgen.tl: docgen.tlg
	TL_MODULE_PATH=./modules ./tl tlmeta docgen.tlg docgen.tl
doc: all docgen.tl
	TL_MODULE_PATH=./modules ./tl docgen.tl vm/task.c vm/evio.c vm/object.c vm/hashmap.c vm/array.c vm/bin.c vm/buffer.c vm/list.c vm/map.c vm/regex.c vm/string.c vm/time.c vm/vm.c modules/init.tl modules/io.tl

PREFIX?=/usr/local
BINDIR:=$(DESTDIR)$(PREFIX)/bin
LIBDIR:=$(DESTDIR)$(PREFIX)/lib
INCDIR:=$(DESTDIR)$(PREFIX)/include
MODDIR:=$(DESTDIR)$(PREFIX)/lib/tl
install: tl tlmeta $(TLG_MODULES) $(C_MODULES) $(BIN_MODULES) modules/tldoc.txt
	mkdir -p $(BINDIR)
	mkdir -p $(LIBDIR)
	mkdir -p $(INCDIR)
	rm -rf $(MODDIR)
	mkdir -p $(MODDIR)
	cp tl $(BINDIR)/
	cp include/tl.h $(INCDIR)/tl.h
	cp modules/*.tl $(MODDIR)/
	cp modules/*.tlb $(MODDIR)/
	cp modules/tldoc.txt $(MODDIR)/
	cp -R modules/live $(MODDIR)/
	cp cmodules/*.mod $(MODDIR)/
	cp tlmeta $(BINDIR)/
	cp tlmeta-base.tl $(MODDIR)/
ifndef NO_GRAPHICS
	$(MAKE) -C graphics install
endif
uninstall:
	rm -rf $(BINDIR)/tl
	rm -rf $(BINDIR)/tlmeta
	rm -rf $(INCDIR)/tl.h
	rm -rf $(MODDIR)
ifndef NO_GRAPHICS
	$(MAKE) -C graphics uninstall
endif

.PHONY: run test clean distclean install uninstall all boot

