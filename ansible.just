# Server provisioning (scripts/ansible/provision.yml). Ansible on the laptop: pipx install ansible. The new server's address until DNS
# points at it: U8VIEWS_NEW_HOST=<ip>. Run as `just ansible::ping`, `just ansible::bootstrap`, ...

# Can Ansible reach the server (as deploy)
ping:
    ansible -i ./scripts/ansible/hosts.ini prod -m ping

# First run on a fresh server: as root (the key the host installed), creates deploy and closes root SSH
bootstrap *args:
    ansible-playbook -i ./scripts/ansible/hosts.ini ./scripts/ansible/provision.yml -e ansible_user=root {{args}}

# Every later run: as deploy with sudo (after changing provision.yml)
provision *args:
    ansible-playbook -i ./scripts/ansible/hosts.ini ./scripts/ansible/provision.yml {{args}}

# What would change, without changing anything
provision-check *args:
    ansible-playbook -i ./scripts/ansible/hosts.ini ./scripts/ansible/provision.yml --check --diff {{args}}

# Ship (no git, no registry): rsync the stage made by `just ship-build` into /var/www/u8views; normally through `just ship`, which builds first
ship *args:
    ansible-playbook -i ./scripts/ansible/hosts.ini ./scripts/ansible/ship.yml {{args}}
