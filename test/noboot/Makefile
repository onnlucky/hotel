SOURCES:=$(shell ls *.tl)
TARGETS:=$(SOURCES:.tl=.tlb)

all: $(TARGETS)

%.tlb: %.tl ../../tools/tlcompiler Makefile $(SOURCES)
	TL_MODULE_PATH=../../modules ../../tl ../../tools/tlcompiler $<

