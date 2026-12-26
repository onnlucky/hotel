import subprocess;print(len(subprocess.run(["cat","big.bin"],stdout=-1).stdout))
